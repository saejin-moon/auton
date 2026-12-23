//! read-only telemetry summaries, metrics, and archive-year extraction

use crate::world::WorldSimInner;
use crate::{
    ExtractedAgent, ExtractedAssembly, ExtractedTileSample, ExtractedYear, MAX_WORLD_ASSEMBLIES,
    SimError, WorldMetrics, YearlySummary,
};
use auton_ca::grid::{CHUNK_DIM, ChunkCoord};
use auton_core::math::{clamp_finite, sanitize_f32};
use auton_mind::social::{LocomotionMode, ReproMode, dialect_intelligibility};
use std::collections::{BTreeMap, BTreeSet};

impl WorldSimInner {
    pub fn extract_year_data(&self, year: u32, max_tile_dim: u32) -> ExtractedYear {
        let full_w = u32::from(self.grid.width.max(1));
        let full_h = u32::from(self.grid.height.max(1));
        let scale = full_w.max(full_h).div_ceil(max_tile_dim.max(1)).max(1);
        let grid_w = full_w.div_ceil(scale).max(1);
        let grid_h = full_h.div_ceil(scale).max(1);
        let mut tiles = Vec::with_capacity((grid_w * grid_h) as usize);

        for oy in 0..grid_h {
            let wy = (oy * scale).min(full_h - 1) as usize;
            let cy = wy / CHUNK_DIM;
            let ly = wy % CHUNK_DIM;
            for ox in 0..grid_w {
                let wx = (ox * scale).min(full_w - 1) as usize;
                let cx = wx / CHUNK_DIM;
                let lx = wx % CHUNK_DIM;
                let cidx = cy * (self.grid.chunks_x as usize) + cx;
                let li = ly * CHUNK_DIM + lx;
                let bt = self.grid.base.get(wx, wy);
                let mut elev_m = bt.elevation_m();
                let mut water_m = if elev_m <= 0.0 {
                    (-elev_m).max(0.5)
                } else {
                    (bt.river_discharge() * 0.15).min(2.5)
                };
                let mut temp_c = bt.temperature_mean_c();
                let mut flora_kcal = if elev_m > 0.0 && bt.surface_moisture() > 0.12 {
                    clamp_finite(bt.surface_moisture() * bt.soil_npk() * 4_200.0, 0.0, 4_800.0)
                } else {
                    0.0
                };
                let mut pathogen = 0.0f32;
                let mut compaction = 0.0f32;
                let mut scent = 0.0f32;
                let has_mark = self.grid.marks.contains_key(&ChunkCoord {
                    cx: cx as u16,
                    cy: cy as u16,
                });
                if let Some(ch) = self.grid.active_chunks.get(cidx).and_then(Option::as_ref) {
                    water_m = ch.hot.water_depth_m[li];
                    temp_c = ch.hot.temperature_c[li];
                    flora_kcal = ch.hot.flora_kcal[li];
                    pathogen = ch.hot.pathogen_load[li];
                    compaction = ch.hot.compaction[li];
                    if let Some(cold) = &ch.cold {
                        elev_m += cold.elevation_delta_m[li];
                        scent = cold.scent_intensity[li];
                    }
                }
                tiles.push(ExtractedTileSample {
                    elev_m,
                    water_m,
                    temp_c,
                    flora_kcal,
                    pathogen,
                    compaction,
                    scent,
                    biome_id: bt.biome_id(),
                    has_mark,
                });
            }
        }

        let mut agents = Vec::new();
        let mut tom_edges = Vec::new();
        let mut lex_sets: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();

        for chunk in &self.chunks {
            for (i, hot) in chunk.hot.iter().enumerate() {
                if !hot.alive() {
                    continue;
                }
                let Some(mind) = chunk.minds.get(i) else {
                    continue;
                };
                let pheno = mind.pheno();
                let repro_mode = match mind.genome.repro_mode() {
                    ReproMode::AsexualFission => 0,
                    ReproMode::Hermaphrodite => 1,
                    ReproMode::MultiMatingType => 2,
                    ReproMode::BinarySexual => 3,
                };
                let loco_mode = match mind.genome.locomotion_mode() {
                    LocomotionMode::Terrestrial => 0,
                    LocomotionMode::Amphibious => 1,
                    LocomotionMode::Climbing => 2,
                };
                let energy_frac = if pheno.energy_cap > 0.0 {
                    clamp_finite(hot.energy_kcal / pheno.energy_cap, 0.0, 1.0)
                } else {
                    0.5
                };
                let aid = hot.id.to_u64();
                agents.push(ExtractedAgent {
                    id: aid,
                    x: hot.x,
                    y: hot.y,
                    z: hot.z,
                    age_ticks: hot.age_ticks,
                    genome: mind.genome.0,
                    body_mass_kg: pheno.body_mass_kg,
                    thermal_pref_c: pheno.thermal_pref_c,
                    homeothermy: pheno.homeothermy,
                    affiliation_polarity: pheno.aff_polarity,
                    offspring_investment: pheno.offspring_investment,
                    repro_mode,
                    loco_mode,
                    signal_channel: mind.genome.preferred_signal_channel() as u8,
                    dialect_vec: mind.dialect_vec,
                    energy_frac,
                    hydration: hot.hydration(),
                    tissue_integrity: hot.tissue_integrity(),
                });

                if let Ok(tslice) = chunk.slab.toms.slice(mind.handles.toms) {
                    for tm in tslice {
                        if tm.occupied
                            && let Some(other) = tm.agent
                        {
                            let strength =
                                (tm.attachment() + tm.valence_ema().abs() * 0.5).clamp(0.0, 1.0);
                            if strength > 0.01 {
                                tom_edges.push((aid, other.to_u64(), strength));
                            }
                        }
                    }
                }
                if let Ok(lslice) = chunk.slab.lexicon.slice(mind.handles.lexicon) {
                    let count = (mind.lex_len as usize).min(lslice.len());
                    if count > 0 {
                        let set = lex_sets.entry(aid).or_default();
                        for entry in &lslice[..count] {
                            if entry.occupied() {
                                set.insert(entry.symbol_bits);
                            }
                        }
                    }
                }
            }
        }

        let assemblies = self
            .assemblies
            .iter()
            .map(|a| {
                let total_mass_kg: f32 = a.nodes.iter().map(|n| n.comp.total_grams() * 0.001).sum();
                let max_temp_c = a
                    .nodes
                    .iter()
                    .map(|n| n.temp_k - 273.15)
                    .fold(-273.15f32, f32::max);
                let has_hollow = a.nodes.iter().any(|n| n.geom.hollowness > 0.25);
                let has_fluid = a.nodes.iter().any(|n| n.cavity_fluid.total_grams() > 0.0);
                ExtractedAssembly {
                    id: a.id.to_u64(),
                    x_m: a.x_m,
                    y_m: a.y_m,
                    z_m: a.z_m,
                    node_count: a.nodes.len(),
                    total_mass_kg: sanitize_f32(total_mass_kg, 0.0),
                    max_temp_c: sanitize_f32(max_temp_c, 0.0),
                    open_circuit_emf_v: sanitize_f32(a.cache.open_circuit_emf_v, 0.0),
                    circuit_current_a: sanitize_f32(a.circuit_current_a, 0.0),
                    angular_vel_rad_s: sanitize_f32(a.angular_vel_rad_s, 0.0),
                    effective_wing_area_m2: sanitize_f32(a.cache.effective_wing_area_m2, 0.0),
                    has_conductive_loop: a.cache.has_conductive_loop,
                    has_axle: a.cache.has_axle,
                    has_hollow,
                    has_fluid,
                }
            })
            .collect();

        ExtractedYear {
            year,
            width: self.grid.width,
            height: self.grid.height,
            grid_scale: scale,
            grid_w,
            grid_h,
            tiles,
            agents,
            assemblies,
            tom_edges,
            lex_sets,
        }
    }

    pub fn collect_yearly_summary(&self, year: u32) -> Result<YearlySummary, SimError> {
        let mut pop = 0usize;
        let mut active_chunks = 0usize;
        let mut mass_sum = 0.0f32;
        let mut temp_sum = 0.0f32;
        let mut homeo_sum = 0.0f32;
        let mut aff_sum = 0.0f32;
        let mut inv_sum = 0.0f32;
        let mut repro_counts = [0u32; 4];
        let mut loco_counts = [0u32; 3];
        let mut grammar_nodes_total = 0usize;
        let mut lexicon_bindings_total = 0usize;
        let mut distinct_options_active = 0usize;
        let mut option_depth_sum = 0usize;
        let mut tom_val_sum = 0.0f32;
        let mut tom_att_sum = 0.0f32;
        let mut tom_fear_sum = 0.0f32;
        let mut tom_contacts = 0u64;
        let mut dialect_div_sum = 0.0f32;
        let mut dialect_pairs = 0u64;

        for chunk in &self.chunks {
            if !chunk.hot.is_empty() {
                active_chunks += 1;
            }
            grammar_nodes_total += chunk.grammar_nodes as usize;
            lexicon_bindings_total += chunk.lexicon_bindings as usize;
            distinct_options_active += chunk.option_count as usize;
            option_depth_sum += chunk.option_depth_sum as usize;
            tom_val_sum += chunk.tom_valence_sum;
            tom_att_sum += chunk.tom_attachment_sum;
            tom_fear_sum += chunk.tom_fear_sum;
            tom_contacts += chunk.tom_contacts;

            for mind in &chunk.minds {
                pop += 1;
                let p = mind.pheno();
                mass_sum += p.body_mass_kg;
                temp_sum += p.thermal_pref_c;
                homeo_sum += p.homeothermy;
                aff_sum += p.aff_polarity;
                inv_sum += p.offspring_investment;
                let r_idx = match mind.genome.repro_mode() {
                    ReproMode::AsexualFission => 0,
                    ReproMode::Hermaphrodite => 1,
                    ReproMode::MultiMatingType => 2,
                    ReproMode::BinarySexual => 3,
                };
                repro_counts[r_idx] += 1;
                let l_idx = match mind.genome.locomotion_mode() {
                    LocomotionMode::Terrestrial => 0,
                    LocomotionMode::Amphibious => 1,
                    LocomotionMode::Climbing => 2,
                };
                loco_counts[l_idx] += 1;
            }
            if chunk.minds.len() >= 2 {
                let d0 = &chunk.minds[0].dialect_vec;
                let d1 = &chunk.minds[1].dialect_vec;
                let intel = dialect_intelligibility(d0, d1);
                dialect_div_sum += clamp_finite(1.0 - intel, 0.0, 1.0);
                dialect_pairs += 1;
            }
        }

        let inv_pop = if pop > 0 { 1.0 / pop as f32 } else { 0.0 };
        let inv_tom = if tom_contacts > 0 { 1.0 / tom_contacts as f32 } else { 0.0 };
        let inv_opt = if distinct_options_active > 0 {
            1.0 / distinct_options_active as f32
        } else {
            0.0
        };
        let inv_dia = if dialect_pairs > 0 {
            1.0 / dialect_pairs as f32
        } else {
            0.0
        };

        let max_assembly_nodes = self
            .assemblies
            .iter()
            .map(|a| a.nodes.len())
            .max()
            .unwrap_or(0);

        Ok(YearlySummary {
            year,
            tick: self.tick.get(),
            population: pop,
            total_births: self.counters.total_births,
            total_deaths: self.counters.total_deaths,
            total_migrations: self.counters.total_migrations,
            active_chunks,
            mean_body_mass_kg: sanitize_f32(mass_sum * inv_pop, 0.0),
            mean_thermal_pref_c: sanitize_f32(temp_sum * inv_pop, 0.0),
            mean_homeothermy: sanitize_f32(homeo_sum * inv_pop, 0.0),
            mean_affiliation_polarity: sanitize_f32(aff_sum * inv_pop, 0.0),
            mean_offspring_investment: sanitize_f32(inv_sum * inv_pop, 0.0),
            repro_counts,
            loco_counts,
            live_assemblies: self.assemblies.len().min(MAX_WORLD_ASSEMBLIES),
            max_assembly_nodes,
            max_temp_c: sanitize_f32(self.counters.max_temp_c, 0.0),
            max_current_a: sanitize_f32(self.counters.max_current_a, 0.0),
            max_altitude_m: sanitize_f32(self.counters.max_altitude_m, 0.0),
            peak_pathogen_load: if self.config.ablations.ablate_pathogens {
                0.0
            } else {
                sanitize_f32(self.counters.peak_pathogen_load, 0.0)
            },
            active_marks: self.counters.active_marks,
            distinct_options_active,
            mean_option_depth: sanitize_f32(option_depth_sum as f32 * inv_opt, 0.0),
            grammar_nodes_total,
            lexicon_bindings_total,
            mean_dialect_divergence: sanitize_f32(dialect_div_sum * inv_dia, 0.0),
            mean_valence: if self.config.ablations.ablate_tom {
                0.0
            } else {
                sanitize_f32(tom_val_sum * inv_tom, 0.0)
            },
            mean_attachment: if self.config.ablations.ablate_tom {
                0.0
            } else {
                sanitize_f32(tom_att_sum * inv_tom, 0.0)
            },
            mean_fear: if self.config.ablations.ablate_tom {
                0.0
            } else {
                sanitize_f32(tom_fear_sum * inv_tom, 0.0)
            },
        })
    }

    pub fn collect_metrics(&self) -> Result<WorldMetrics, SimError> {
        let sum = self.collect_yearly_summary(self.tick.year() as u32)?;
        let hash = self.canonical_hash()?;
        let hash_no_cfg = self.canonical_state_hash_excluding_config()?;
        Ok(WorldMetrics {
            start_population: self.counters.start_population,
            end_population: self.population(),
            min_population: self.counters.min_population,
            max_population: self.counters.max_population,
            total_births: self.counters.total_births,
            total_deaths: self.counters.total_deaths,
            total_migrations: self.counters.total_migrations,
            social_contacts: self.counters.social_contacts,
            provisions: self.counters.provisions,
            force_impulses: self.counters.force_impulses,
            signal_exchanges: self.counters.signal_exchanges,
            scent_emissions: self.counters.scent_emissions,
            marks_scratched: self.counters.marks_scratched,
            excavations: self.counters.excavations,
            assemblies_created: self.counters.assemblies_created,
            em_pulses_emitted: self.counters.em_pulses_emitted,
            live_assemblies: sum.live_assemblies,
            max_assembly_nodes: sum.max_assembly_nodes,
            max_temp_c: sum.max_temp_c,
            max_current_a: sum.max_current_a,
            max_altitude_m: sum.max_altitude_m,
            peak_pathogen_load: sum.peak_pathogen_load,
            active_chunks: sum.active_chunks,
            active_marks: sum.active_marks,
            distinct_options_active: sum.distinct_options_active,
            mean_option_depth: sum.mean_option_depth,
            grammar_nodes_total: sum.grammar_nodes_total,
            lexicon_bindings_total: sum.lexicon_bindings_total,
            mean_dialect_divergence: sum.mean_dialect_divergence,
            mean_valence: sum.mean_valence,
            mean_attachment: sum.mean_attachment,
            mean_fear: sum.mean_fear,
            agent_slot_pool_len: self.agent_pool.len(),
            state_hash_hex: hash.to_hex().to_string(),
            state_hash_no_cfg_hex: hash_no_cfg.to_hex().to_string(),
        })
    }
}
