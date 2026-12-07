//! Localhost-only `axum` HTTP server powering the 1990s pure-canvas `unosim-translate` desktop:
//! minimal `<canvas>` shell, binary RGBA cartographic rasters, and structured JSON endpoints.

use crate::cluster::{CommunityLayer, cluster_color};
use crate::compare::{ComparePayload, build_comparison, format_repro_command};
use crate::graphs::{build_agent_network, build_culture_network};
use crate::index::RunIndex;
use crate::raster::{RasterLayer, render_culture_raster, render_raster};
use crate::store::{RunSlot, WorldStore};
use crate::translate::{
    TranslatedBlock, format_agent_handle, format_symbol_hex, motor_name, stratum_name,
    synthesize_chronicle, translate_agent, translate_assembly, translate_community,
    translate_grammar_expr, translate_option, translate_tile,
};
use crate::views;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use unosim_ca::CHUNK_DIM;
use unosim_core::TICKS_PER_YEAR;

const STYLE_CSS: &str = include_str!("../assets/style.css");
const FONT_JS: &str = include_str!("../assets/font5x7.js");
const SIM90S_JS: &str = include_str!("../assets/sim90s.js");

#[derive(Debug, Deserialize)]
struct TileQuery {
    year: u32,
    x: u16,
    y: u16,
    run: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct EntityQuery {
    year: Option<u32>,
    run: Option<String>,
}

fn parse_run(s: Option<&str>) -> RunSlot {
    match s {
        Some("compare") => RunSlot::Compare,
        _ => RunSlot::Primary,
    }
}

fn resolve_optional_year(index: &RunIndex, requested: Option<u32>) -> Result<u32, StatusCode> {
    match requested {
        None => Ok(index.latest_year()),
        Some(y) if index.years.contains(&y) => Ok(y),
        Some(_) => Err(StatusCode::NOT_FOUND),
    }
}

async fn css_handler() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLE_CSS)
}

async fn font_js_handler() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/javascript; charset=utf-8")], FONT_JS)
}

async fn sim90s_js_handler() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/javascript; charset=utf-8")], SIM90S_JS)
}

async fn desktop_page(State(store): State<Arc<WorldStore>>) -> impl IntoResponse {
    views::desktop_shell(store.primary())
}

#[derive(Serialize)]
struct YearSummaryPoint {
    year: u32,
    population: usize,
    births: u64,
    deaths: u64,
    live_assemblies: usize,
    mean_mass_kg: f32,
    mean_thermal_pref_c: f32,
    mean_homeothermy: f32,
    mean_affiliation: f32,
    repro_counts: [u32; 4],
    max_temp_c: f32,
    peak_pathogen: f32,
    dialect_divergence: f32,
    options_active: usize,
    grammar_nodes: usize,
}

#[derive(Serialize)]
struct MetaResponse {
    width: u32,
    height: u32,
    tile_meters: f32,
    world_seed: u64,
    years: Vec<u32>,
    compare_years: Vec<u32>,
    has_compare: bool,
    has_exact_lineage: bool,
    has_localized_peaks: bool,
    repro_cmd_primary: String,
    series: Vec<YearSummaryPoint>,
}

async fn api_meta(State(store): State<Arc<WorldStore>>) -> impl IntoResponse {
    let idx = store.primary();
    let series: Vec<YearSummaryPoint> = idx
        .years
        .iter()
        .filter_map(|&yr| {
            idx.summaries.get(&yr).map(|s| YearSummaryPoint {
                year: yr,
                population: s.population,
                births: s.total_births,
                deaths: s.total_deaths,
                live_assemblies: s.live_assemblies,
                mean_mass_kg: s.mean_body_mass_kg,
                mean_thermal_pref_c: s.mean_thermal_pref_c,
                mean_homeothermy: s.mean_homeothermy,
                mean_affiliation: s.mean_affiliation_polarity,
                repro_counts: s.repro_counts,
                max_temp_c: s.max_temp_c,
                peak_pathogen: s.peak_pathogen_load,
                dialect_divergence: s.mean_dialect_divergence,
                options_active: s.distinct_options_active,
                grammar_nodes: s.grammar_nodes_total,
            })
        })
        .collect();
    let compare_years = store.compare().map(|c| c.years.clone()).unwrap_or_default();
    let repro_cmd_primary =
        format_repro_command(&idx.meta, idx.latest_year().max(1), "world.sqlite");
    Json(MetaResponse {
        width: idx.meta.grid_width,
        height: idx.meta.grid_height,
        tile_meters: idx.meta.tile_meters,
        world_seed: idx.meta.world_seed,
        years: idx.years.clone(),
        compare_years,
        has_compare: store.compare().is_some(),
        has_exact_lineage: idx.has_exact_lineage,
        has_localized_peaks: idx.has_localized_peaks,
        repro_cmd_primary,
        series,
    })
}

async fn api_raster(
    State(store): State<Arc<WorldStore>>,
    Path((year, layer_name)): Path<(u32, String)>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let Some(layer) = RasterLayer::parse(&layer_name) else {
        return (StatusCode::BAD_REQUEST, "unknown raster layer").into_response();
    };
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let r = if layer == RasterLayer::Culture {
        render_culture_raster(idx, &hyd, year)
    } else {
        render_raster(&hyd, layer)
    };
    let mut resp = r.rgba.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    h.insert("X-Raster-Width", HeaderValue::from_str(&r.width.to_string()).unwrap());
    h.insert("X-Raster-Height", HeaderValue::from_str(&r.height.to_string()).unwrap());
    h.insert("X-Raster-Scale", HeaderValue::from_str(&r.scale.to_string()).unwrap());
    resp
}

#[derive(Serialize)]
struct OverlayAgent<'a> {
    id: u64,
    handle: String,
    x: u16,
    y: u16,
    endo: f32,
    loco: u8,
    mass: f32,
    social_id: &'a str,
    dialect_id: &'a str,
}

#[derive(Serialize)]
struct OverlaySocialLink {
    x1: u16,
    y1: u16,
    x2: u16,
    y2: u16,
    w: f32,
    color_hex: &'static str,
}

#[derive(Serialize)]
struct OverlayAssembly {
    id: u64,
    x: f32,
    y: f32,
    nodes: usize,
    hollow: bool,
}

#[derive(Serialize)]
struct OverlayCommunity<'a> {
    id: &'a str,
    layer: &'static str,
    member_count: usize,
    centroid: (f32, f32),
    core_point: (f32, f32),
    color_hex: &'static str,
    hull: &'a [(f32, f32)],
}

#[derive(Serialize)]
struct OverlayResponse<'a> {
    year: u32,
    agents: Vec<OverlayAgent<'a>>,
    assemblies: Vec<OverlayAssembly>,
    communities: Vec<OverlayCommunity<'a>>,
    social_links: Vec<OverlaySocialLink>,
}

async fn api_overlay(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !idx.years.contains(&year) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let tm = idx.meta.tile_meters.max(1.0);
    let agents_raw = idx.year_agents.get(&year).map(|v| v.as_slice()).unwrap_or(&[]);
    let mut agent_by_id: BTreeMap<u64, (u16, u16, &str)> = BTreeMap::new();
    let agents: Vec<OverlayAgent> = agents_raw
        .iter()
        .map(|a| {
            let social_id = a
                .community_ids
                .iter()
                .find(|c| c.starts_with("C-S"))
                .map(|s| s.as_str())
                .unwrap_or("");
            let dialect_id = a
                .community_ids
                .iter()
                .find(|c| c.starts_with("C-D"))
                .map(|s| s.as_str())
                .unwrap_or("");
            agent_by_id.insert(a.id, (a.x, a.y, social_id));
            OverlayAgent {
                id: a.id,
                handle: format_agent_handle(a.id),
                x: a.x,
                y: a.y,
                endo: a.homeothermy,
                loco: a.loco_mode as u8,
                mass: a.body_mass_kg,
                social_id,
                dialect_id,
            }
        })
        .collect();
    let assemblies: Vec<OverlayAssembly> = idx
        .year_assemblies
        .get(&year)
        .map(|list| {
            list.iter()
                .map(|a| OverlayAssembly {
                    id: a.id,
                    x: a.x_m / tm,
                    y: a.y_m / tm,
                    nodes: a.node_count,
                    hollow: a.has_hollow,
                })
                .collect()
        })
        .unwrap_or_default();
    let communities: Vec<OverlayCommunity> = idx
        .communities
        .get(&year)
        .map(|list| {
            list.iter()
                .map(|c| OverlayCommunity {
                    id: &c.id,
                    layer: c.layer.key(),
                    member_count: c.members.len(),
                    centroid: c.centroid,
                    core_point: c.core_point,
                    color_hex: cluster_color(&c.id).1,
                    hull: &c.hull,
                })
                .collect()
        })
        .unwrap_or_default();

    // Strongest spatially separated social-bond trust arcs (`dist >= 2`, cell-deduped, capped at 360)
    // so Social Bonds render as readable inter-valley bond webs rather than continent-wide polygon sheets.
    let mut cand_links: Vec<(f32, u16, u16, u16, u16, &'static str)> = Vec::new();
    if let Some(tom_edges) = idx.year_tom_edges.get(&year) {
        for &(a, b, w) in tom_edges {
            let (Some(&(x1, y1, sa)), Some(&(x2, y2, sb))) =
                (agent_by_id.get(&a), agent_by_id.get(&b))
            else {
                continue;
            };
            let dx = x1 as f32 - x2 as f32;
            let dy = y1 as f32 - y2 as f32;
            if dx * dx + dy * dy < 4.0 {
                continue;
            }
            let fid = if !sa.is_empty() { sa } else { sb };
            let col = if fid.is_empty() { "#44ffff" } else { cluster_color(fid).1 };
            cand_links.push((w, x1, y1, x2, y2, col));
        }
    }
    cand_links.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| (a.1, a.2).cmp(&(b.1, b.2))));
    let mut seen_cells: BTreeSet<((u16, u16), (u16, u16), &str)> = BTreeSet::new();
    let mut social_links: Vec<OverlaySocialLink> = Vec::new();
    for (w, x1, y1, x2, y2, col) in cand_links {
        let c1 = (x1 / 3, y1 / 3);
        let c2 = (x2 / 3, y2 / 3);
        let pair = if c1 <= c2 { (c1, c2, col) } else { (c2, c1, col) };
        if seen_cells.insert(pair) {
            social_links.push(OverlaySocialLink {
                x1,
                y1,
                x2,
                y2,
                w,
                color_hex: col,
            });
            if social_links.len() >= 360 {
                break;
            }
        }
    }

    Json(OverlayResponse {
        year,
        agents,
        assemblies,
        communities,
        social_links,
    })
    .into_response()
}

async fn api_network(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Json(build_agent_network(idx, &hyd, year)).into_response()
}

async fn api_culture(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Json(build_culture_network(idx, &hyd, year)).into_response()
}

async fn api_chronicle(State(store): State<Arc<WorldStore>>) -> impl IntoResponse {
    let entries = synthesize_chronicle(store.primary());
    Json(entries)
}

#[derive(Serialize)]
struct LabResponse {
    has_compare: bool,
    repro_cmd_primary: String,
    compare: Option<ComparePayload>,
}

async fn api_lab(State(store): State<Arc<WorldStore>>) -> impl IntoResponse {
    let idx = store.primary();
    let repro_cmd_primary =
        format_repro_command(&idx.meta, idx.latest_year().max(1), "world.sqlite");
    let compare = store.compare().map(|c| build_comparison(idx, c));
    Json(LabResponse {
        has_compare: compare.is_some(),
        repro_cmd_primary,
        compare,
    })
}

#[derive(Serialize)]
struct InspectorLink {
    label: String,
    kind: &'static str,
    target: String,
}

#[derive(Serialize)]
struct InspectorGlyph {
    bits: u64,
    bits_hex: String,
    hex: String,
    rule: String,
}

#[derive(Serialize)]
struct BlueprintNode {
    idx: usize,
    mass_kg: f32,
    temp_c: f32,
    hollow: bool,
    has_fluid: bool,
    bond: &'static str,
}

#[derive(Serialize)]
struct BlueprintJoint {
    a: u8,
    b: u8,
    kind: &'static str,
    snapped: bool,
}

#[derive(Serialize)]
struct InspectorPayload {
    kind: &'static str,
    title: String,
    subtitle: String,
    text: TranslatedBlock,
    stats: Vec<(String, String)>,
    items: Vec<String>,
    links: Vec<InspectorLink>,
    path: Vec<(u32, f32, f32)>,
    glyphs: Vec<InspectorGlyph>,
    blueprint_nodes: Vec<BlueprintNode>,
    blueprint_joints: Vec<BlueprintJoint>,
}

async fn api_tile(State(store): State<Arc<WorldStore>>, Query(q): Query<TileQuery>) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if (q.x as u32) >= idx.meta.grid_width || (q.y as u32) >= idx.meta.grid_height {
        return (StatusCode::BAD_REQUEST, "tile coordinates out of bounds").into_response();
    }
    let Ok(hyd) = store.get_year(slot, q.year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let w = hyd.width as usize;
    let Some(base) = hyd.base.get((q.y as usize) * w + (q.x as usize)) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let dt = RunIndex::dynamic_tile(&hyd.dynamic.active_chunks, hyd.width, q.x, q.y);
    let chunks_x = w / CHUNK_DIM;
    let c_idx = ((q.y as usize) / CHUNK_DIM) * chunks_x + ((q.x as usize) / CHUNK_DIM);
    let mark_count = hyd
        .dynamic
        .active_chunks
        .get(c_idx)
        .and_then(|o| o.as_ref())
        .map(|ch| ch.marks.iter().filter(|m| m.x == q.x && m.y == q.y).count())
        .unwrap_or(0);
    let item_count = hyd
        .dynamic
        .chunks
        .get(c_idx)
        .map(|ch| ch.ground_items.iter().filter(|it| it.x == q.x && it.y == q.y).count())
        .unwrap_or(0);
    let text = translate_tile(q.x, q.y, base, dt, mark_count, item_count);
    let eff_elev = base.elevation_m + dt.map(|d| d.elevation_delta_m).unwrap_or(0.0);
    let temp = dt.map(|d| d.temperature_c).unwrap_or(base.temperature_mean_c);
    let flora = dt.map(|d| d.flora_kcal).unwrap_or_else(|| {
        if base.elevation_m > 0.0 && base.elevation_m < 195.0 {
            (base.soil_npk * base.surface_moisture * 4800.0).clamp(0.0, 5500.0)
        } else {
            0.0
        }
    });
    // Detect nearby cultural (<=14 tiles) and spatial co-habitation (<=12 tiles) communities around (q.x, q.y)
    let mut near_dialects: BTreeMap<String, usize> = BTreeMap::new();
    let mut near_spatial: BTreeSet<String> = BTreeSet::new();
    if let Some(agents) = idx.year_agents.get(&q.year) {
        for a in agents {
            let dx = a.x as f32 - q.x as f32;
            let dy = a.y as f32 - q.y as f32;
            let d2 = dx * dx + dy * dy;
            if d2 <= 196.0 {
                for cid in &a.community_ids {
                    if cid.starts_with("C-D") {
                        *near_dialects.entry(cid.clone()).or_insert(0) += 1;
                    } else if d2 <= 144.0 && cid.starts_with("C-P") {
                        near_spatial.insert(cid.clone());
                    }
                }
            }
        }
    }
    let mut d_ranked: Vec<(usize, String)> = near_dialects.into_iter().map(|(c, cnt)| (cnt, c)).collect();
    d_ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let culture_summary = if d_ranked.is_empty() {
        "wilderness".to_string()
    } else {
        d_ranked.iter().take(2).map(|(_, c)| c.as_str()).collect::<Vec<_>>().join(" + ")
    };

    let stats = vec![
        ("ELEV".into(), format!("{eff_elev:.1} m")),
        ("TEMP".into(), format!("{temp:.1} C")),
        ("FLORA".into(), format!("{flora:.0} kcal")),
        ("RIVER Q".into(), format!("{:.1}", base.river_discharge)),
        ("CULTURE".into(), culture_summary),
        ("MARKS/ITEMS".into(), format!("{mark_count}/{item_count}")),
    ];
    let items: Vec<String> = base
        .strata_layers
        .iter()
        .enumerate()
        .map(|(i, &s)| format!("L{i}: {}", stratum_name(s)))
        .collect();
    let mut links: Vec<InspectorLink> = Vec::new();
    for (_, cid) in d_ranked.into_iter().take(3) {
        links.push(InspectorLink {
            label: format!("CULT {cid}"),
            kind: "community",
            target: cid,
        });
    }
    for cid in near_spatial.into_iter().take(3) {
        links.push(InspectorLink {
            label: format!("ZONE {cid}"),
            kind: "community",
            target: cid,
        });
    }
    let _ = CommunityLayer::Dialect;
    Json(InspectorPayload {
        kind: "tile",
        title: format!("TILE ({}, {})", q.x, q.y),
        subtitle: format!("YEAR {} · BASIN {}", q.year, base.basin_id),
        text,
        stats,
        items,
        links,
        path: Vec::new(),
        glyphs: Vec::new(),
        blueprint_nodes: Vec::new(),
        blueprint_joints: Vec::new(),
    })
    .into_response()
}

async fn api_agent(
    State(store): State<Arc<WorldStore>>,
    Path(agent_id): Path<u64>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(yr) = resolve_optional_year(idx, q.year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, yr) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    for ch in &hyd.dynamic.chunks {
        for (i, h) in ch.hot.iter().enumerate() {
            if h.alive && h.id.as_u64() == agent_id {
                let cold = &ch.cold[i];
                let path_raw = idx.agent_paths.get(&agent_id).map(|v| v.as_slice()).unwrap_or(&[]);
                let rec = idx
                    .year_agents
                    .get(&yr)
                    .and_then(|v| v.iter().find(|a| a.id == agent_id));
                let comms = rec.map(|a| a.community_ids.as_slice()).unwrap_or(&[]);
                let text = translate_agent(
                    yr,
                    h,
                    cold,
                    ch.held_matter[i].as_ref(),
                    path_raw,
                    comms,
                );
                let g = &cold.genome;
                let age_y = (h.age_ticks as f32) / (TICKS_PER_YEAR as f32);
                let stats = vec![
                    ("AGE".into(), format!("{age_y:.1} yr")),
                    ("MASS".into(), format!("{:.1} kg", g.body_mass_kg())),
                    ("ENERGY".into(), format!("{:.0}/{:.0}", h.energy_kcal, g.energy_capacity_kcal())),
                    ("HYDRATION".into(), format!("{:.0}%", h.hydration * 100.0)),
                    ("INTEGRITY".into(), format!("{:.0}%", h.tissue_integrity * 100.0)),
                    ("THERMO".into(), format!("{:.2}", g.thermoregulation_homeothermy())),
                    ("AFFIL".into(), format!("{:+.2}", g.affiliation_polarity())),
                    ("PATHOGEN".into(), format!("{:.2}", h.pathogen_load)),
                ];
                let mut links = Vec::new();
                for c in comms {
                    links.push(InspectorLink {
                        label: format!("GROUP {c}"),
                        kind: "community",
                        target: c.clone(),
                    });
                }
                if let Some(r) = rec {
                    if let Some(pa) = r.parent_a {
                        links.push(InspectorLink {
                            label: format!("PARENT {}", format_agent_handle(pa)),
                            kind: "agent",
                            target: pa.to_string(),
                        });
                    }
                    if let Some(pb) = r.parent_b {
                        links.push(InspectorLink {
                            label: format!("CO-PAR {}", format_agent_handle(pb)),
                            kind: "agent",
                            target: pb.to_string(),
                        });
                    }
                }
                for tm in cold.tom_models.iter().filter(|m| m.occupied).take(6) {
                    if let Some(peer) = tm.agent {
                        let pid = peer.as_u64();
                        links.push(InspectorLink {
                            label: format!("{} ({:+.2})", format_agent_handle(pid), tm.valence_ema),
                            kind: "agent",
                            target: pid.to_string(),
                        });
                    }
                }
                let mut opts: Vec<_> = cold.options.iter().filter(|o| o.occupied).collect();
                opts.sort_by(|a, b| {
                    b.distinct_prim_count()
                        .cmp(&a.distinct_prim_count())
                        .then_with(|| b.uses.cmp(&a.uses))
                });
                let mut items: Vec<String> = opts
                    .into_iter()
                    .take(6)
                    .map(|o| {
                        let len = (o.step_len as usize).clamp(1, 8);
                        let seq = o.steps[..len]
                            .iter()
                            .map(|s| motor_name(s.prim))
                            .collect::<Vec<_>>()
                            .join(" -> ");
                        format!("[{}x] {}", o.uses, seq)
                    })
                    .collect();
                for ep in cold.episodes.iter().rev().filter(|e| e.occupied).take(3) {
                    items.push(format!(
                        "MEM T{}: {} @({},{}) d={:+.2}",
                        ep.tick,
                        motor_name(unosim_mind::MotorPrim::from_u8(ep.motor_prim)),
                        ep.location.x,
                        ep.location.y,
                        ep.homeo_delta
                    ));
                }
                let glyphs: Vec<InspectorGlyph> = cold
                    .lexicon
                    .iter()
                    .filter(|l| l.occupied)
                    .take(8)
                    .map(|l| InspectorGlyph {
                        bits: l.symbol_bits,
                        bits_hex: format!("{:016X}", l.symbol_bits),
                        hex: format_symbol_hex(l.symbol_bits),
                        rule: translate_grammar_expr(&cold.grammar, l.expr_idx, 0),
                    })
                    .collect();
                let path: Vec<(u32, f32, f32)> = path_raw
                    .iter()
                    .map(|&(y, x, py)| (y, x as f32, py as f32))
                    .collect();
                let _ = translate_option;
                return Json(InspectorPayload {
                    kind: "agent",
                    title: format!("ORGANISM {}", format_agent_handle(agent_id)),
                    subtitle: format!("YEAR {} · POS ({}, {}) · ID #{}", yr, h.x, h.y, agent_id),
                    text,
                    stats,
                    items,
                    links,
                    path,
                    glyphs,
                    blueprint_nodes: Vec::new(),
                    blueprint_joints: Vec::new(),
                })
                .into_response();
            }
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn api_community(
    State(store): State<Arc<WorldStore>>,
    Path(cid): Path<String>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(yr) = resolve_optional_year(idx, q.year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(cluster) = idx
        .communities
        .get(&yr)
        .and_then(|list| list.iter().find(|c| c.id == cid))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let path_raw = idx.community_paths.get(&cid).map(|v| v.as_slice()).unwrap_or(&[]);
    let text = translate_community(cluster, path_raw);
    let stats = vec![
        ("LAYER".into(), cluster.layer.key().to_uppercase()),
        ("MEMBERS".into(), cluster.members.len().to_string()),
        ("AVG MASS".into(), format!("{:.1} kg", cluster.mean_mass_kg)),
        ("THERMO".into(), format!("{:.2}", cluster.mean_homeothermy)),
        ("AFFIL".into(), format!("{:+.2}", cluster.mean_affiliation)),
        (
            "REPRO".into(),
            format!(
                "A:{} H:{} M:{} B:{}",
                cluster.repro_counts[0],
                cluster.repro_counts[1],
                cluster.repro_counts[2],
                cluster.repro_counts[3]
            ),
        ),
    ];
    let links: Vec<InspectorLink> = cluster
        .members
        .iter()
        .take(18)
        .map(|&m| InspectorLink {
            label: format_agent_handle(m),
            kind: "agent",
            target: m.to_string(),
        })
        .collect();
    let path: Vec<(u32, f32, f32)> = path_raw.iter().map(|&(y, x, py, _)| (y, x, py)).collect();
    Json(InspectorPayload {
        kind: "community",
        title: format!("GROUP {}", cluster.id),
        subtitle: format!(
            "YEAR {} · {} · ({:.0}, {:.0})",
            cluster.year,
            cluster.layer.label(),
            cluster.centroid.0,
            cluster.centroid.1
        ),
        text,
        stats,
        items: Vec::new(),
        links,
        path,
        glyphs: Vec::new(),
        blueprint_nodes: Vec::new(),
        blueprint_joints: Vec::new(),
    })
    .into_response()
}

async fn api_assembly(
    State(store): State<Arc<WorldStore>>,
    Path(aid): Path<u64>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(yr) = resolve_optional_year(idx, q.year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, yr) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    for (id, asm) in hyd.dynamic.assemblies.iter() {
        if id.as_u64() == aid {
            let text = translate_assembly(asm);
            let max_t = asm
                .nodes
                .iter()
                .map(|n| n.temp_k - 273.15)
                .fold(20.0_f32, f32::max);
            let stats = vec![
                ("NODES".into(), asm.nodes.len().to_string()),
                ("JOINTS".into(), asm.joints.len().to_string()),
                ("MASS".into(), format!("{:.2} kg", asm.cache.total_mass_kg)),
                ("MAX T".into(), format!("{max_t:.1} C")),
                ("EMF".into(), format!("{:.2} V", asm.cache.open_circuit_emf_v)),
                ("CURRENT".into(), format!("{:.2} A", asm.circuit_current_a)),
            ];
            let blueprint_nodes: Vec<BlueprintNode> = asm
                .nodes
                .iter()
                .enumerate()
                .map(|(i, n)| BlueprintNode {
                    idx: i,
                    mass_kg: n.comp.total_grams() * 0.001,
                    temp_c: n.temp_k - 273.15,
                    hollow: n.geom.hollowness > 0.35,
                    has_fluid: n.cavity_fluid.total_grams() > 1.0,
                    bond: match n.comp.bond {
                        unosim_ca::BondPhase::Metallic => "metal",
                        unosim_ca::BondPhase::CovalentNetwork => "stone",
                        unosim_ca::BondPhase::MolecularOrg => "organic",
                        unosim_ca::BondPhase::IonicBrine => "brine",
                        unosim_ca::BondPhase::Gas => "gas",
                    },
                })
                .collect();
            let blueprint_joints: Vec<BlueprintJoint> = asm
                .joints
                .iter()
                .map(|j| BlueprintJoint {
                    a: j.a,
                    b: j.b,
                    kind: match j.kind {
                        unosim_ca::JointKind::Rigid => "rigid",
                        unosim_ca::JointKind::AxleHinge => "axle",
                        unosim_ca::JointKind::FlexibleTether => "tether",
                        unosim_ca::JointKind::SealedCavity => "sealed",
                        unosim_ca::JointKind::ConductiveTouch => "wire",
                        unosim_ca::JointKind::CompliantGap => "gap",
                    },
                    snapped: j.snapped,
                })
                .collect();
            return Json(InspectorPayload {
                kind: "assembly",
                title: format!("ASSEMBLY #{aid}"),
                subtitle: format!("YEAR {} · ({:.0}m, {:.0}m)", yr, asm.x_m, asm.y_m),
                text,
                stats,
                items: Vec::new(),
                links: Vec::new(),
                path: Vec::new(),
                glyphs: Vec::new(),
                blueprint_nodes,
                blueprint_joints,
            })
            .into_response();
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

pub fn build_router(store: Arc<WorldStore>) -> Router {
    Router::new()
        .route("/", get(desktop_page))
        .route("/api/meta", get(api_meta))
        .route("/api/year/:year/raster/:layer", get(api_raster))
        .route("/api/year/:year/overlay", get(api_overlay))
        .route("/api/network/:year", get(api_network))
        .route("/api/culture/:year", get(api_culture))
        .route("/api/chronicle", get(api_chronicle))
        .route("/api/lab", get(api_lab))
        .route("/api/tile", get(api_tile))
        .route("/api/agent/:id", get(api_agent))
        .route("/api/community/:cid", get(api_community))
        .route("/api/assembly/:aid", get(api_assembly))
        .route("/assets/style.css", get(css_handler))
        .route("/assets/font5x7.js", get(font_js_handler))
        .route("/assets/sim90s.js", get(sim90s_js_handler))
        .with_state(store)
}

pub async fn serve(store: Arc<WorldStore>, bind: &str, port: u16) -> Result<(), String> {
    let addr = format!("{bind}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("bind {addr}: {e}"))?;
    let app = build_router(store);
    axum::serve(listener, app)
        .await
        .map_err(|e| format!("serve error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use unosim_core::ProfileConfig;
    use unosim_sim::run_sweep_to_archive;

    async fn http_get_bytes(addr: SocketAddr, path: &str) -> (u16, Vec<u8>) {
        let p = path.to_string();
        tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            let req = format!("GET {p} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
            stream.write_all(req.as_bytes()).unwrap();
            let mut buf = Vec::new();
            stream.read_to_end(&mut buf).unwrap();
            let sep = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            let head = std::str::from_utf8(&buf[..sep]).unwrap();
            let status = head
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse::<u16>()
                .unwrap();
            (status, buf[sep + 4..].to_vec())
        })
        .await
        .unwrap()
    }

    async fn http_get(addr: SocketAddr, path: &str) -> (u16, String) {
        let (st, b) = http_get_bytes(addr, path).await;
        (st, String::from_utf8_lossy(&b).to_string())
    }

    #[tokio::test]
    async fn server_serves_1990s_canvas_shell_all_json_apis_rasters_and_rejects_oob_cleanly() {
        let path_a = std::env::temp_dir().join(format!("unosim_srv_a_{}.sqlite", std::process::id()));
        let path_b = std::env::temp_dir().join(format!("unosim_srv_b_{}.sqlite", std::process::id()));
        let _ = run_sweep_to_archive(ProfileConfig::research_default(42, 64), 2, 30, false, &path_a, |_, _| {})
            .expect("sweep a");
        let mut cfg_b = ProfileConfig::research_default(42, 64);
        cfg_b.ablations.ablate_imitation = true;
        let _ = run_sweep_to_archive(cfg_b, 1, 30, false, &path_b, |_, _| {}).expect("sweep b");

        let store = Arc::new(WorldStore::open(&path_a, Some(&path_b)).expect("open"));
        let sample_agent = store.primary().year_agents.get(&0).and_then(|v| v.first()).map(|a| a.id);
        let sample_comm = store
            .primary()
            .communities
            .get(&0)
            .and_then(|v| v.first())
            .map(|c| c.id.clone());
        let sample_asm = store
            .primary()
            .year_assemblies
            .get(&1)
            .and_then(|v| v.first())
            .map(|a| a.id);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(store);
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let (st_root, body) = http_get(addr, "/").await;
        assert_eq!(st_root, 200);
        assert!(body.contains("<!DOCTYPE html>"));
        assert!(body.contains("id=\"screen\""));
        assert!(body.contains("/assets/font5x7.js"));
        assert!(body.contains("/assets/sim90s.js"));
        assert!(!body.contains("src=\"http") && !body.contains("href=\"http"));

        for route in [
            "/assets/style.css",
            "/assets/font5x7.js",
            "/assets/sim90s.js",
            "/api/meta",
            "/api/chronicle",
            "/api/lab",
            "/api/year/1/overlay",
            "/api/year/1/overlay?run=compare",
            "/api/network/1",
            "/api/culture/1",
            "/api/tile?year=1&x=10&y=10",
        ] {
            let (st, _) = http_get(addr, route).await;
            assert_eq!(st, 200, "route {route}");
        }

        let (st_ov, body_ov) = http_get(addr, "/api/year/1/overlay").await;
        assert_eq!(st_ov, 200);
        assert!(body_ov.contains("\"social_links\""));
        assert!(body_ov.contains("\"dialect_id\""));
        let (st_tile, body_tile) = http_get(addr, "/api/tile?year=1&x=10&y=10").await;
        assert_eq!(st_tile, 200);
        assert!(body_tile.contains("\"CULTURE\""));

        let (st_r, bytes_r) = http_get_bytes(addr, "/api/year/1/raster/terrain").await;
        assert_eq!(st_r, 200);
        assert_eq!(bytes_r.len(), 64 * 64 * 4);
        assert_eq!(http_get(addr, "/api/year/2/raster/terrain?run=compare").await.0, 404);
        assert!(matches!(http_get(addr, "/api/tile?year=1&x=9999&y=9999").await.0, 400 | 404));
        if let Some(aid) = sample_agent {
            assert_eq!(http_get(addr, &format!("/api/agent/{aid}?year=0")).await.0, 200);
            assert_eq!(http_get(addr, &format!("/api/agent/{aid}?year=9999")).await.0, 404);
        }
        if let Some(cid) = sample_comm {
            assert_eq!(http_get(addr, &format!("/api/community/{cid}?year=0")).await.0, 200);
            assert_eq!(http_get(addr, &format!("/api/community/{cid}?year=9999")).await.0, 404);
        }
        if let Some(asmid) = sample_asm {
            assert_eq!(http_get(addr, &format!("/api/assembly/{asmid}?year=1")).await.0, 200);
            assert_eq!(http_get(addr, &format!("/api/assembly/{asmid}?year=9999")).await.0, 404);
        }
        assert_eq!(http_get(addr, "/api/agent/999999999?year=0").await.0, 404);
        assert_eq!(http_get(addr, "/api/assembly/999999999?year=1").await.0, 404);
        assert_eq!(http_get(addr, "/api/community/NO_SUCH?year=0").await.0, 404);
        assert_eq!(http_get(addr, "/api/year/999/raster/terrain").await.0, 404);
        assert_eq!(http_get(addr, "/api/year/1/raster/nonexistent").await.0, 400);

        handle.abort();
        let _ = std::fs::remove_file(&path_a);
        let _ = std::fs::remove_file(&path_b);
    }

    #[tokio::test]
    async fn server_handles_extinct_zero_population_archive_cleanly() {
        let path = std::env::temp_dir().join(format!("unosim_srv_extinct_{}.sqlite", std::process::id()));
        let _ = run_sweep_to_archive(ProfileConfig::research_default(42, 64), 1, 0, false, &path, |_, _| {})
            .expect("extinct sweep");
        let store = Arc::new(WorldStore::open(&path, None).expect("open extinct"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(store);
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        for route in [
            "/",
            "/api/meta",
            "/api/chronicle",
            "/api/lab",
            "/api/year/1/overlay",
            "/api/year/1/raster/terrain",
            "/api/network/1",
            "/api/culture/1",
            "/api/tile?year=1&x=10&y=10",
        ] {
            let (status, _) = http_get(addr, route).await;
            assert_eq!(status, 200, "extinct route {route}");
        }

        handle.abort();
        let _ = std::fs::remove_file(&path);
    }
}
