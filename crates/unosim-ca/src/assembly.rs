//! V5 Sparse Multi-Node `StructuralAssembly` (`<= 64` nodes) & Two-Level Cached
//! SI-Unit Physics Solvers (`kg, m, s, W, N·m, V, A`):
//! - Level 1: Cached structural/conductance/inertia/buoyancy/optical/acoustic matrix
//! - Level 2: Strictly passive Thermo-Fluid (`P(n,T,V)`), EM (`Ohm + Faraday/Lorentz + CompliantGap`),
//!   `FlexibleTether/Cordage` tension, Archimedes buoyancy, rolling traction, and Aerodynamic Lift.

use crate::element::{BondPhase, ELEMENT_COUNT, ELEMENT_TABLE, Element, MatterComp};
use crate::geometry::PhysicalGeometry;
use serde::{Deserialize, Serialize};
pub use unosim_core::{AssemblyId, AssemblyMarker};
use unosim_core::math::{cbrtf, clamp_finite, cosf, expf, lnf, powf, sinf, sqrtf};

pub const MAX_ASSEMBLY_NODES: usize = 64;
pub const MAX_ASSEMBLY_JOINTS: usize = 128;
pub const GRAVITY_M_S2: f32 = 9.80665;
pub const AIR_DENSITY_KG_M3: f32 = 1.225;
pub const WATER_DENSITY_KG_M3: f32 = 1000.0;
pub const ATM_PRESSURE_PA: f32 = 101_325.0;
pub const GAS_CONSTANT_R: f32 = 8.31446;
pub const FARADAY_C_MOL: f32 = 96_485.33;

/// Physical coupling joint between two nodes inside a `StructuralAssembly` (zero tool/machine names).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum JointKind {
    Rigid = 0,
    AxleHinge = 1,
    FlexibleTether = 2,
    SealedCavity = 3,
    ConductiveTouch = 4,
    CompliantGap = 5,
}

/// One physical component node inside a `StructuralAssembly`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AssemblyNode {
    pub comp: MatterComp,
    pub geom: PhysicalGeometry,
    /// Current node temperature (Kelvin).
    pub temp_k: f32,
    /// Contained fluid/gas parcel inside a hollow/sealed cavity node.
    pub cavity_fluid: MatterComp,
    /// Relative local displacement for tethered/compliant nodes (m).
    pub strain_m: f32,
}

impl Default for AssemblyNode {
    fn default() -> Self {
        Self {
            comp: MatterComp::default(),
            geom: PhysicalGeometry::default(),
            temp_k: 293.15,
            cavity_fluid: MatterComp::default(),
            strain_m: 0.0,
        }
    }
}

/// Physical joint edge connecting node indices `a` and `b`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AssemblyJoint {
    pub a: u8,
    pub b: u8,
    pub kind: JointKind,
    pub rest_length_m: f32,
    pub stiffness_n_m: f32,
    pub gap_closed: bool,
    pub snapped: bool,
}

/// Level-1 cached physical matrices rebuilt only on topology/geometry changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AssemblyTopologyCache {
    pub total_mass_kg: f32,
    pub displaced_water_mass_kg: f32,
    pub moment_of_inertia_kg_m2: f32,
    pub effective_wing_area_m2: f32,
    pub effective_lift_cl: f32,
    pub effective_drag_cd: f32,
    pub effective_rolling_mu_base: f32,
    pub open_circuit_emf_v: f32,
    pub total_resistance_ohm: f32,
    /// Symmetric Faraday/Lorentz flux constant `k` (`V/(rad/s)` == `N·m/A`).
    pub em_coupling_k: f32,
    pub has_conductive_loop: bool,
    pub conductive_node_count: u8,
    pub anode_node_idx: u8,
    pub has_anode: bool,
    pub has_compliant_gap: bool,
    pub gap_actuation_current_a: f32,
    pub sealed_cavity_vol_m3: f32,
    pub piston_area_m2: f32,
    pub has_axle: bool,
    pub optical_focus_gain: f32,
    pub acoustic_fundamental_hz: f32,
}

/// Damped EM wave pulse emitted by rapid current shifts (`dI/dt`) in open linear conductors.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EmWavePulse {
    pub origin_x_m: f32,
    pub origin_y_m: f32,
    pub freq_bin: u8,
    pub amplitude: f32,
    pub payload_u64: u64,
}

/// Environment boundary inputs for one SI-calibrated assembly step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssemblyEnv {
    pub ambient_temp_k: f32,
    pub solar_flux_w_m2: f32,
    pub terrain_elev_m: f32,
    pub terrain_slope_rad: f32,
    pub terrain_roughness: f32,
    pub water_depth_m: f32,
    pub water_flow_m_s: f32,
    pub wind_speed_m_s: f32,
    pub external_torque_n_m: f32,
    pub external_thrust_n: f32,
    /// World-space heading (radians, 0 = +X, pi/2 = +Y) along which `external_thrust_n` acts.
    pub thrust_heading_rad: f32,
    pub angle_of_attack_rad: f32,
    pub tether_stretch_m: f32,
}

impl Default for AssemblyEnv {
    fn default() -> Self {
        Self {
            ambient_temp_k: 293.15,
            solar_flux_w_m2: 400.0,
            terrain_elev_m: 10.0,
            terrain_slope_rad: 0.0,
            terrain_roughness: 0.35,
            water_depth_m: 0.0,
            water_flow_m_s: 0.0,
            wind_speed_m_s: 0.0,
            external_torque_n_m: 0.0,
            external_thrust_n: 0.0,
            thrust_heading_rad: 0.0,
            angle_of_attack_rad: 0.08,
            tether_stretch_m: 0.0,
        }
    }
}

/// Diagnostics returned by one SI step (used for conservation & passivity verification).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AssemblyStepReport {
    pub cavity_pressure_pa: f32,
    pub thermal_torque_n_m: f32,
    pub circuit_current_a: f32,
    pub joule_heat_w: f32,
    pub em_mech_power_w: f32,
    pub em_source_power_w: f32,
    pub max_tether_tension_n: f32,
    pub tethers_snapped: u32,
    pub buoyant_force_n: f32,
    pub lift_force_n: f32,
    pub drag_force_n: f32,
    pub is_floating: bool,
    pub is_airborne: bool,
    pub em_pulse: Option<EmWavePulse>,
}

/// Sparse multi-node physical assembly residing in a global `SoaPool` (stepped in canonical ID order).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StructuralAssembly {
    pub id: AssemblyId,
    pub nodes: Vec<AssemblyNode>,
    pub joints: Vec<AssemblyJoint>,
    pub x_m: f32,
    pub y_m: f32,
    pub z_m: f32,
    pub vx_m_s: f32,
    pub vy_m_s: f32,
    pub vz_m_s: f32,
    pub angular_vel_rad_s: f32,
    pub circuit_current_a: f32,
    pub topology_dirty: bool,
    pub cache: AssemblyTopologyCache,
}

fn mean_molar_mass_g_mol(comp: &MatterComp) -> f32 {
    let tot = comp.total_grams();
    if tot <= 1e-6 {
        return 18.0;
    }
    let mut moles = 0.0_f32;
    for s in 0..6 {
        let id = comp.ids[s];
        let g = comp.grams[s];
        if id != Element::EMPTY && (id as usize) < ELEMENT_COUNT && g > 1e-6 {
            let aw = ELEMENT_TABLE[id as usize].atomic_mass.max(1.0);
            moles += g / aw;
        }
    }
    if moles <= 1e-6 {
        18.0
    } else {
        // Approximate diatomic/molecular gas average (~1.6x atomic mean for H2O/CO2/N2)
        clamp_finite((tot / moles) * 1.6, 2.0, 200.0)
    }
}

impl StructuralAssembly {
    pub fn new(id: AssemblyId, x_m: f32, y_m: f32, z_m: f32) -> Self {
        Self {
            id,
            nodes: Vec::new(),
            joints: Vec::new(),
            x_m,
            y_m,
            z_m,
            vx_m_s: 0.0,
            vy_m_s: 0.0,
            vz_m_s: 0.0,
            angular_vel_rad_s: 0.0,
            circuit_current_a: 0.0,
            topology_dirty: true,
            cache: AssemblyTopologyCache::default(),
        }
    }

    pub fn add_node(&mut self, node: AssemblyNode) -> Option<u8> {
        if self.nodes.len() >= MAX_ASSEMBLY_NODES {
            return None;
        }
        let idx = self.nodes.len() as u8;
        self.nodes.push(node);
        self.topology_dirty = true;
        Some(idx)
    }

    pub fn bind(&mut self, a: u8, b: u8, kind: JointKind, rest_length_m: f32, stiffness_n_m: f32) -> bool {
        if self.joints.len() >= MAX_ASSEMBLY_JOINTS
            || (a as usize) >= self.nodes.len()
            || (b as usize) >= self.nodes.len()
            || a == b
        {
            return false;
        }
        self.joints.push(AssemblyJoint {
            a,
            b,
            kind,
            rest_length_m: rest_length_m.max(0.01),
            stiffness_n_m: stiffness_n_m.max(10.0),
            gap_closed: false,
            snapped: false,
        });
        self.topology_dirty = true;
        true
    }

    /// Detach the last node and any joints referencing it (physical disassembly / recycling).
    pub fn pop_node(&mut self) -> Option<AssemblyNode> {
        if self.nodes.is_empty() {
            return None;
        }
        let last_idx = (self.nodes.len() - 1) as u8;
        self.joints.retain(|j| j.a != last_idx && j.b != last_idx);
        let node = self.nodes.pop();
        self.topology_dirty = true;
        node
    }

    /// Level 1: Rebuild cached physical matrices strictly from current nodes & joints.
    pub fn rebuild_topology_cache(&mut self) {
        let mut cache = AssemblyTopologyCache::default();
        let mut total_mass = 0.0_f32;
        let mut total_vol = 0.0_f32;
        let mut wing_area = 0.0_f32;
        let mut weighted_cl = 0.0_f32;
        let mut best_wheel_mu = 0.85_f32;
        let mut cond_r_sum = 0.0_f32;
        let mut cond_nodes = 0u8;
        let mut max_coil_helicity = 0.0_f32;
        let mut max_ferro_mu = 1.0_f32;
        let mut max_focus = 1.0_f32;
        let mut best_cavity_vol = 0.0_f32;

        let n_len = self.nodes.len().min(MAX_ASSEMBLY_NODES);
        let mut is_cond = [false; MAX_ASSEMBLY_NODES];
        let mut is_brine = [false; MAX_ASSEMBLY_NODES];
        let mut node_redox = [0.0_f32; MAX_ASSEMBLY_NODES];

        for (idx, n) in self.nodes.iter().take(n_len).enumerate() {
            let p = n.comp.derive_props(n.temp_k);
            let fluid_m = n.cavity_fluid.mass_kg();
            total_mass += p.mass_kg + fluid_m;
            // Displaced volume = solid material volume + sealed hollow interior (solid rocks sink, hollow hulls float!)
            let solid_vol = p.mass_kg / p.density_kg_m3.max(100.0);
            let hollow_vol = n.geom.volume_m3
                * clamp_finite(n.geom.hollowness, 0.0, 0.98)
                * clamp_finite(1.0 - n.geom.porosity, 0.0, 1.0);
            total_vol += solid_vol + hollow_vol;

            let area = n.geom.planform_area_m2();
            let cl_ref = n.geom.aero_lift_coeff(0.10);
            if cl_ref > 0.15 {
                wing_area += area;
                weighted_cl += area * cl_ref;
            }

            let on_axle = self.joints.iter().any(|j| {
                !j.snapped && j.kind == JointKind::AxleHinge && (j.a as usize == idx || j.b as usize == idx)
            });
            if on_axle {
                cache.has_axle = true;
                best_wheel_mu = best_wheel_mu.min(n.geom.rolling_resistance_coeff(0.0));
            }

            if n.comp.bond == BondPhase::IonicBrine && n.comp.total_grams() > 5.0 {
                is_brine[idx] = true;
            }
            if p.resistivity_ohm_m < 1e-2 && n.comp.oxidation < 0.85 {
                is_cond[idx] = true;
                node_redox[idx] = p.redox_potential_v;
                let len = n.geom.characteristic_length_m().max(0.05);
                let cross = (n.geom.volume_m3 / len).max(1e-6);
                cond_r_sum += (p.resistivity_ohm_m * len / cross).max(0.01);
                cond_nodes = cond_nodes.saturating_add(1);
                if n.geom.helicity > 0.2 {
                    max_coil_helicity = max_coil_helicity.max(n.geom.helicity);
                }
            }
            if p.relative_permeability > max_ferro_mu {
                max_ferro_mu = p.relative_permeability;
            }
            if n.geom.hollowness > 0.35 && n.geom.porosity < 0.15 {
                best_cavity_vol += n.geom.volume_m3 * n.geom.hollowness;
            }
            if n.geom.curvature > 0.35 && n.geom.porosity < 0.15 {
                max_focus = max_focus.max(1.0 + 4.5 * n.geom.curvature * sqrtf(area).min(2.0));
            }
        }

        // Verify true conductive graph connectivity (BFS across ConductiveTouch edges)
        let mut best_emf = 0.0_f32;
        let mut best_anode: Option<u8> = None;
        let mut has_cond_component = false;
        let mut visited = [false; MAX_ASSEMBLY_NODES];
        let mut queue = [0usize; MAX_ASSEMBLY_NODES];

        for start in 0..n_len {
            if visited[start] || (!is_cond[start] && !is_brine[start]) {
                continue;
            }
            let mut qh = 0usize;
            let mut qt = 0usize;
            visited[start] = true;
            queue[qt] = start;
            qt += 1;

            let mut comp_conds = 0u32;
            let mut comp_has_brine = false;
            let mut comp_max_e = f32::NEG_INFINITY;
            let mut comp_min_e = f32::INFINITY;
            let mut comp_anode = 0u8;

            while qh < qt {
                let u = queue[qh];
                qh += 1;
                if is_cond[u] {
                    comp_conds += 1;
                    if node_redox[u] > comp_max_e {
                        comp_max_e = node_redox[u];
                    }
                    if node_redox[u] < comp_min_e {
                        comp_min_e = node_redox[u];
                        comp_anode = u as u8;
                    }
                }
                if is_brine[u] {
                    comp_has_brine = true;
                }
                for j in &self.joints {
                    if j.snapped || j.kind != JointKind::ConductiveTouch {
                        continue;
                    }
                    let nb = if j.a as usize == u {
                        j.b as usize
                    } else if j.b as usize == u {
                        j.a as usize
                    } else {
                        continue;
                    };
                    if nb < n_len && !visited[nb] && (is_cond[nb] || is_brine[nb]) {
                        visited[nb] = true;
                        queue[qt] = nb;
                        qt += 1;
                    }
                }
            }
            if comp_conds >= 2 {
                has_cond_component = true;
                if comp_has_brine && comp_max_e > comp_min_e {
                    let emf = clamp_finite(comp_max_e - comp_min_e, 0.0, 4.5);
                    if emf > best_emf {
                        best_emf = emf;
                        best_anode = Some(comp_anode);
                    }
                }
            }
        }

        let sealed_joints = self
            .joints
            .iter()
            .filter(|j| !j.snapped && j.kind == JointKind::SealedCavity)
            .count();
        let min_gap_force = self
            .joints
            .iter()
            .filter(|j| !j.snapped && j.kind == JointKind::CompliantGap)
            .map(|j| j.stiffness_n_m * j.rest_length_m)
            .fold(f32::INFINITY, f32::min);
        let has_gap = min_gap_force.is_finite();

        cache.total_mass_kg = total_mass.max(0.01);
        cache.displaced_water_mass_kg = total_vol * WATER_DENSITY_KG_M3;
        cache.moment_of_inertia_kg_m2 = (cache.total_mass_kg * 0.25).max(0.05);
        cache.effective_wing_area_m2 = wing_area;
        cache.effective_lift_cl = if wing_area > 1e-4 {
            weighted_cl / wing_area
        } else {
            0.0
        };
        cache.effective_drag_cd = clamp_finite(0.04 + 0.08 * cache.effective_lift_cl * cache.effective_lift_cl, 0.04, 1.2);
        cache.effective_rolling_mu_base = if cache.has_axle { best_wheel_mu } else { 0.65 };

        cache.has_conductive_loop = has_cond_component;
        cache.conductive_node_count = cond_nodes.max(1);
        cache.open_circuit_emf_v = best_emf;
        if let Some(an) = best_anode {
            cache.has_anode = true;
            cache.anode_node_idx = an;
        }
        cache.total_resistance_ohm = clamp_finite(cond_r_sum + 0.25, 0.1, 1e6);

        // Symmetric Faraday/Lorentz flux constant k (V/(rad/s) == N·m/A)
        if cache.has_conductive_loop && cache.has_axle && max_coil_helicity > 0.2 && max_ferro_mu > 10.0 {
            let mu_factor = clamp_finite(lnf(max_ferro_mu) / 5.0, 0.2, 2.0);
            cache.em_coupling_k = clamp_finite(0.25 * max_coil_helicity * mu_factor, 0.02, 2.0);
        }
        cache.has_compliant_gap = has_gap;
        // Derive actuation threshold from physical spring restoring force (k * x_0) vs coil magnetic pull
        if has_gap {
            let mag_gain = if max_ferro_mu > 10.0 && max_coil_helicity > 0.2 {
                3.5 * max_coil_helicity * clamp_finite(lnf(max_ferro_mu) / 5.0, 0.5, 2.0)
            } else {
                0.4
            };
            cache.gap_actuation_current_a = clamp_finite(sqrtf(min_gap_force / mag_gain.max(0.1)), 0.1, 25.0);
        } else {
            cache.gap_actuation_current_a = 25.0;
        }

        if sealed_joints > 0 && best_cavity_vol > 1e-5 {
            cache.sealed_cavity_vol_m3 = best_cavity_vol;
            cache.piston_area_m2 = clamp_finite(powf(best_cavity_vol, 2.0 / 3.0) * 0.5, 0.001, 0.5);
        }
        cache.optical_focus_gain = max_focus;

        cache.acoustic_fundamental_hz = if best_cavity_vol > 1e-5 {
            clamp_finite(
                343.0 / (2.0 * std::f32::consts::PI * cbrtf(best_cavity_vol).max(0.02)),
                40.0,
                4000.0,
            )
        } else {
            0.0
        };

        self.cache = cache;
        self.topology_dirty = false;
    }

    /// Level 2: Step active SI physics strictly conserving energy and guaranteeing passivity at any `dt`.
    pub fn step_si(&mut self, env: &AssemblyEnv, dt_s: f32) -> AssemblyStepReport {
        if self.topology_dirty {
            self.rebuild_topology_cache();
        }
        let mut rep = AssemblyStepReport::default();
        let dt = clamp_finite(dt_s, 0.01, 60.0);
        let amb_k = clamp_finite(env.ambient_temp_k, 50.0, 3500.0);

        // 1. Unconditionally stable exponential solar heating/cooling & Carnot/First-Law Thermo-Fluid torque
        let mut thermal_torque = 0.0_f32;
        for n in &mut self.nodes {
            let p = n.comp.derive_props(n.temp_k);
            let fp = n.cavity_fluid.derive_props(n.temp_k);
            let cap_j_k = (p.mass_kg * p.specific_heat_j_kgk + fp.mass_kg * fp.specific_heat_j_kgk).max(10.0);
            let area = n.geom.planform_area_m2();
            let h_loss = (2.0 + 4.0 * env.wind_speed_m_s.max(0.0)) * area;
            let solar_w = if self.cache.optical_focus_gain > 1.05 {
                env.solar_flux_w_m2.max(0.0) * area * self.cache.optical_focus_gain * 0.25
            } else {
                0.0
            };
            // Exact analytical ODE solution: T(t+dt) = T_eq + (T(t) - T_eq) * exp(-h_loss * dt / cap_j_k)
            let t_eq = clamp_finite(amb_k + solar_w / h_loss.max(1e-4), 50.0, 3500.0);
            let decay = expf(-(h_loss * dt) / cap_j_k);
            n.temp_k = clamp_finite(t_eq + (n.temp_k - t_eq) * decay, 50.0, 3500.0);

            if self.cache.sealed_cavity_vol_m3 > 1e-5 && n.cavity_fluid.total_grams() > 1.0 {
                let fp2 = n.cavity_fluid.derive_props(n.temp_k);
                if n.temp_k > fp2.t_boil_k * 0.98 {
                    let mm = mean_molar_mass_g_mol(&n.cavity_fluid);
                    let moles = (n.cavity_fluid.total_grams() / mm).max(0.01);
                    let pressure_pa = clamp_finite(
                        moles * GAS_CONSTANT_R * n.temp_k / self.cache.sealed_cavity_vol_m3,
                        ATM_PRESSURE_PA,
                        5.0e6,
                    );
                    rep.cavity_pressure_pa = rep.cavity_pressure_pa.max(pressure_pa);
                    let overpressure = (pressure_pa - ATM_PRESSURE_PA).max(0.0);
                    if self.cache.has_axle && overpressure > 1000.0 {
                        // Second Law Carnot efficiency ceiling (uses cold sink min(amb_k, t_boil_k * 0.95))
                        let t_sink = amb_k.min(fp2.t_boil_k * 0.95);
                        let carnot = clamp_finite(1.0 - t_sink / n.temp_k.max(1.0), 0.0, 0.85);
                        let tau_raw = overpressure * self.cache.piston_area_m2 * 0.08 * carnot.max(0.05);
                        let omega_eff = self.angular_vel_rad_s.abs().max(0.5);
                        let req_work_j = tau_raw * omega_eff * dt;
                        let avail_heat_j = ((n.temp_k - fp2.t_boil_k * 0.95).max(0.0)) * cap_j_k;
                        let actual_work_j = req_work_j.min(avail_heat_j);
                        let tau_eff = if req_work_j > 1e-6 {
                            tau_raw * (actual_work_j / req_work_j)
                        } else {
                            0.0
                        };
                        n.temp_k = clamp_finite(n.temp_k - actual_work_j / cap_j_k, 50.0, 3500.0);
                        thermal_torque += tau_eff;
                    }
                }
            }
        }
        rep.thermal_torque_n_m = thermal_torque;

        // 2. Strictly Passive Electromagnetic Solver (Ohm + symmetric Faraday/Lorentz + finite battery + CompliantGap)
        // Compute exact closed-form exponential rotor evolution FIRST so integrated Joule heat & charge
        // over `[0, dt]` strictly satisfy discrete-time First-Law energy conservation for ANY `dt`!
        let prev_i = self.circuit_current_a;
        let k = self.cache.em_coupling_k;
        let r = self.cache.total_resistance_ohm.max(0.1);
        let v_emf = if self.cache.has_conductive_loop {
            self.cache.open_circuit_emf_v
        } else {
            0.0
        };

        let w0 = self.angular_vel_rad_s;
        let mut w1 = w0;
        let mut rotor_thrust_n = 0.0_f32;
        let mut gamma = 0.0_f32;
        let mut w_eq = w0;
        let mut decay = 1.0_f32;

        if self.cache.has_axle {
            let water_rotor_torque = if env.water_depth_m > 0.15 {
                env.water_flow_m_s * env.water_flow_m_s * 12.0
            } else {
                0.0
            };
            // Couple spinning axle to passive mechanical propulsion (wheel/paddle/propeller)
            // while deducting corresponding passive load torque so energy is conserved!
            let can_propel = self.z_m <= env.terrain_elev_m + env.water_depth_m + 0.25
                || self.cache.effective_wing_area_m2 > 0.05;
            let prop_load_coeff = if can_propel { 0.096 } else { 0.0 };
            let drive_torque = env.external_torque_n_m
                + thermal_torque
                + water_rotor_torque
                + if self.cache.has_conductive_loop { k * v_emf / r } else { 0.0 };
            let damp_coeff = 0.15
                + prop_load_coeff
                + if self.cache.has_conductive_loop { (k * k) / r } else { 0.0 };
            let j_inert = self.cache.moment_of_inertia_kg_m2.max(0.05);
            gamma = damp_coeff / j_inert;
            w_eq = clamp_finite(drive_torque / damp_coeff.max(1e-4), -500.0, 500.0);
            decay = expf(-gamma * dt);
            w1 = clamp_finite(w_eq + (w0 - w_eq) * decay, -500.0, 500.0);
            self.angular_vel_rad_s = w1;
            // Exact time-averaged angular speed over [0, dt] for discrete-time-consistent propulsion
            let w_avg = if gamma * dt > 1e-4 {
                w_eq + (w0 - w_eq) * (1.0 - decay) / (gamma * dt)
            } else {
                0.5 * (w0 + w1)
            };
            if can_propel && w_avg.abs() > 0.25 {
                rotor_thrust_n = clamp_finite(w_avg.abs() * 0.8, 0.0, self.cache.total_mass_kg * 6.0);
            }
        }

        if self.cache.has_conductive_loop {
            // Instantaneous power balance at start of step (exact: V*I = I^2*R + (k*I)*w0)
            let i_0 = clamp_finite((v_emf - k * w0) / r, -1e4, 1e4);
            let i_1 = clamp_finite((v_emf - k * w1) / r, -1e4, 1e4);
            self.circuit_current_a = i_1;
            let em_torque_0 = k * i_0;
            rep.circuit_current_a = i_0;
            rep.joule_heat_w = i_0 * i_0 * r;
            rep.em_mech_power_w = em_torque_0 * w0;
            rep.em_source_power_w = v_emf * i_0;

            // Exact closed-form integrals of I(t) and I(t)^2 * R over [0, dt] using
            // I(t) = I_eq + dI * exp(-gamma * t): guarantees discrete-time passivity at ANY dt!
            let (charge_c, joule_energy_j) = if self.cache.has_axle && gamma * dt > 1e-4 {
                let i_eq = (v_emf - k * w_eq) / r;
                let di = -k * (w0 - w_eq) / r;
                let int_e1 = (1.0 - decay) / gamma;
                let int_e2 = (1.0 - decay * decay) / (2.0 * gamma);
                let q = i_eq * dt + di * int_e1;
                let ej = r * (i_eq * i_eq * dt + 2.0 * i_eq * di * int_e1 + di * di * int_e2);
                (q, ej.max(0.0))
            } else {
                (i_0 * dt, (i_0 * i_0 * r * dt).max(0.0))
            };

            // Deposit exact integrated resistive Joule energy across conductive nodes
            let cond_count = (self.cache.conductive_node_count as f32).max(1.0);
            for n in &mut self.nodes {
                let p = n.comp.derive_props(n.temp_k);
                if p.resistivity_ohm_m < 1e-2 && n.comp.oxidation < 0.85 {
                    let cap = (p.mass_kg * p.specific_heat_j_kgk).max(10.0);
                    n.temp_k = clamp_finite(n.temp_k + (joule_energy_j / cond_count) / cap, 50.0, 3500.0);
                }
            }

            // Finite chemical redox battery depletion from exact integrated charge Q = ∫I dt
            if v_emf > 0.01 && charge_c > 1e-4 && self.cache.has_anode {
                let a_idx = self.cache.anode_node_idx as usize;
                if a_idx < self.nodes.len() {
                    let anode = &mut self.nodes[a_idx];
                    let moles_anode = (anode.comp.total_grams() / 65.0).max(0.01);
                    let d_ox = charge_c / (2.0 * FARADAY_C_MOL * moles_anode);
                    anode.comp.oxidation = clamp_finite(anode.comp.oxidation + d_ox, 0.0, 1.0);
                    if anode.comp.oxidation >= 0.85 {
                        self.topology_dirty = true;
                    }
                }
            }

            // CompliantGap magnetic actuation (relay switching) & dI/dt EM wave emission
            let mut gap_toggled = false;
            let i_peak = i_0.abs().max(i_1.abs());
            for j in &mut self.joints {
                if !j.snapped && j.kind == JointKind::CompliantGap {
                    let should_close = i_peak >= self.cache.gap_actuation_current_a;
                    if j.gap_closed != should_close {
                        j.gap_closed = should_close;
                        gap_toggled = true;
                    }
                }
            }
            let di_dt = (i_1 - prev_i).abs() / dt;
            if di_dt > 0.25 || gap_toggled {
                let freq_bin = clamp_finite(di_dt * 4.0, 1.0, 255.0) as u8;
                let phase_bits = (self.angular_vel_rad_s.to_bits() as u64).rotate_left(13);
                rep.em_pulse = Some(EmWavePulse {
                    origin_x_m: self.x_m,
                    origin_y_m: self.y_m,
                    freq_bin,
                    amplitude: clamp_finite(di_dt * 0.5, 0.1, 100.0),
                    payload_u64: (i_1.to_bits() as u64) ^ phase_bits ^ ((freq_bin as u64) << 48),
                });
            }
        }

        // 3. FlexibleTether / Cordage Tensile Mechanics & Fracture
        for j in &mut self.joints {
            if !j.snapped && j.kind == JointKind::FlexibleTether && env.tether_stretch_m > 0.0 {
                let stretch = (env.tether_stretch_m - j.rest_length_m).max(0.0);
                if stretch > 0.0 {
                    let tension_n = j.stiffness_n_m * stretch;
                    rep.max_tether_tension_n = rep.max_tether_tension_n.max(tension_n);
                    let a_idx = j.a as usize;
                    if a_idx < self.nodes.len() {
                        self.nodes[a_idx].strain_m = stretch;
                        let na = &self.nodes[a_idx];
                        let pa = na.comp.derive_props(na.temp_k);
                        let cross_m2 = clamp_finite(
                            na.geom.volume_m3 / na.geom.characteristic_length_m().max(0.05),
                            1e-6,
                            0.05,
                        );
                        let fiber_mult = 0.25 + 0.75 * na.geom.anisotropic_tensile + 0.35 * na.geom.helicity;
                        let max_load_n = (pa.tensile_strength_pa * cross_m2 * fiber_mult * 0.01).max(20.0);
                        if tension_n > max_load_n {
                            j.snapped = true;
                            rep.tethers_snapped += 1;
                        }
                    }
                }
            }
        }

        // 4. Coupled 3D Kinematics: Archimedes Buoyancy, Rolling Friction & Aerodynamic Lift/Drag
        //    Sub-stepped together so horizontal drag, ambient wind, aerodynamic lift, and waterline
        //    buoyancy evolve consistently across large dt=10s Level-2 steps without buoyancy cannons
        //    or ad-hoc airspeed decay.
        let m = self.cache.total_mass_kg.max(0.01);
        let weight_n = m * GRAVITY_M_S2;
        let cl = if self.cache.effective_wing_area_m2 > 1e-4 {
            clamp_finite(
                self.cache.effective_lift_cl + 2.0 * std::f32::consts::PI * (env.angle_of_attack_rad - 0.10),
                -1.5,
                2.2,
            )
        } else {
            0.0
        };
        let water_surface_z = env.terrain_elev_m + env.water_depth_m;
        let hull_height_m = cbrtf((self.cache.displaced_water_mass_kg / WATER_DENSITY_KG_M3).max(0.001)).max(0.15);
        let mu = self.cache.effective_rolling_mu_base + 0.35 * clamp_finite(env.terrain_roughness, 0.0, 1.0);
        let dir_x = cosf(env.thrust_heading_rad);
        let dir_y = sinf(env.thrust_heading_rad);
        let total_thrust_n = env.external_thrust_n + rotor_thrust_n;
        let wind_m_s = env.wind_speed_m_s.max(0.0);

        let sub_steps = (dt.ceil() as u32).clamp(1, 10);
        let sub_dt = dt / (sub_steps as f32);
        let mut last_lift_n = 0.0_f32;
        let mut last_aero_drag_n = 0.0_f32;
        let mut last_buoy_n = 0.0_f32;
        let mut last_floating = false;

        for _ in 0..sub_steps {
            let sub_speed_h = sqrtf(self.vx_m_s * self.vx_m_s + self.vy_m_s * self.vy_m_s);
            let sub_airspeed = sub_speed_h + wind_m_s;
            let sub_rho = AIR_DENSITY_KG_M3 * expf(-(self.z_m.max(0.0)) / 8500.0);
            let sub_lift = (0.5 * sub_rho * sub_airspeed * sub_airspeed * cl * self.cache.effective_wing_area_m2)
                .min(weight_n * 2.5);
            let sub_aero_drag = 0.5
                * sub_rho
                * sub_airspeed
                * sub_airspeed
                * self.cache.effective_drag_cd
                * self.cache.effective_wing_area_m2.max(0.05);

            let sub_frac = if env.water_depth_m > 0.1 && self.z_m < water_surface_z {
                clamp_finite((water_surface_z - self.z_m) / hull_height_m, 0.0, 1.0)
            } else {
                0.0
            };
            let sub_buoy = self.cache.displaced_water_mass_kg * GRAVITY_M_S2 * sub_frac;
            let sub_floating = env.water_depth_m > 0.1
                && self.cache.displaced_water_mass_kg * GRAVITY_M_S2 >= weight_n
                && self.z_m <= water_surface_z + 0.15;
            let sub_on_ground = self.z_m <= env.terrain_elev_m + 0.05 && !sub_floating;

            let sub_ground_drag = if sub_on_ground {
                ((weight_n - sub_lift).max(0.0)) * mu
            } else if sub_floating || sub_frac > 0.0 {
                0.5 * WATER_DENSITY_KG_M3 * sub_speed_h * sub_speed_h * 0.04
            } else {
                0.0
            };
            let sub_slope = if sub_on_ground { weight_n * sinf(env.terrain_slope_rad) } else { 0.0 };

            // Coupled horizontal integration (thrust vs slope + aero/ground/water drag)
            let fx_drive = total_thrust_n * dir_x - sub_slope * dir_x;
            let fy_drive = total_thrust_n * dir_y - sub_slope * dir_y;
            let mut vx_next = self.vx_m_s + (fx_drive / m) * sub_dt;
            let mut vy_next = self.vy_m_s + (fy_drive / m) * sub_dt;
            let v_mag = sqrtf(vx_next * vx_next + vy_next * vy_next);
            let drag_dv = ((sub_aero_drag + sub_ground_drag) / m) * sub_dt;
            if v_mag <= drag_dv {
                vx_next = 0.0;
                vy_next = 0.0;
            } else if v_mag > 1e-6 {
                let scale = (v_mag - drag_dv) / v_mag;
                vx_next *= scale;
                vy_next *= scale;
            }
            let h_damp = if sub_on_ground { expf(-0.45 * sub_dt) } else { expf(-0.08 * sub_dt) };
            self.vx_m_s = clamp_finite(vx_next * h_damp, -250.0, 250.0);
            self.vy_m_s = clamp_finite(vy_next * h_damp, -250.0, 250.0);
            self.x_m += self.vx_m_s * sub_dt;
            self.y_m += self.vy_m_s * sub_dt;

            // Coupled vertical integration (hydrostatic waterline equilibrium + aerodynamic lift)
            if sub_floating && sub_lift < weight_n {
                let eq_submerged = clamp_finite(
                    weight_n / (self.cache.displaced_water_mass_kg * GRAVITY_M_S2).max(1e-3),
                    0.05,
                    1.0,
                );
                let eq_z = (water_surface_z - eq_submerged * hull_height_m).max(env.terrain_elev_m);
                self.z_m += (eq_z - self.z_m) * clamp_finite(0.4 * sub_dt, 0.05, 1.0);
                self.vz_m_s = 0.0;
            } else {
                let prev_z = self.z_m;
                let az = (sub_lift + sub_buoy - weight_n) / m;
                let vz_damp = if sub_frac > 0.0 { expf(-1.2 * sub_dt) } else { expf(-0.35 * sub_dt) };
                self.vz_m_s = clamp_finite((self.vz_m_s + az * sub_dt) * vz_damp, -80.0, 80.0);
                self.z_m += self.vz_m_s * sub_dt;
                if prev_z < water_surface_z && sub_buoy > 0.0 && self.z_m > water_surface_z {
                    if sub_lift < weight_n {
                        self.z_m = water_surface_z;
                        if self.vz_m_s > 0.0 {
                            self.vz_m_s = 0.0;
                        }
                    } else {
                        // Winged craft lifting off water cannot inherit artificial submerged buoyancy cannon impulse
                        let max_aero_vz = ((sub_lift - weight_n).max(0.0) / m) * sub_dt + 2.0;
                        if self.vz_m_s > max_aero_vz {
                            self.vz_m_s = max_aero_vz;
                            self.z_m = water_surface_z + self.vz_m_s * sub_dt;
                        }
                    }
                }
                if self.z_m <= env.terrain_elev_m {
                    self.z_m = env.terrain_elev_m;
                    if self.vz_m_s < 0.0 {
                        self.vz_m_s = 0.0;
                    }
                }
            }
            last_lift_n = sub_lift;
            last_aero_drag_n = sub_aero_drag;
            last_buoy_n = sub_buoy;
            last_floating = sub_floating;
        }

        rep.lift_force_n = last_lift_n;
        rep.drag_force_n = last_aero_drag_n;
        rep.buoyant_force_n = last_buoy_n;
        rep.is_floating = last_floating && self.z_m <= water_surface_z + 0.15;
        rep.is_airborne = self.z_m > water_surface_z + 0.25;

        rep
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::Element;

    fn copper_coil_node(grams: f32) -> AssemblyNode {
        AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::Cu, grams)], 0.0, 0.8, BondPhase::Metallic),
            geom: PhysicalGeometry {
                volume_m3: 0.002,
                eccentricity: 0.85,
                helicity: 0.9,
                ..Default::default()
            },
            temp_k: 293.15,
            ..Default::default()
        }
    }

    fn iron_core_node(grams: f32) -> AssemblyNode {
        AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::Fe, grams)], 0.0, 0.8, BondPhase::Metallic),
            geom: PhysicalGeometry {
                volume_m3: 0.003,
                eccentricity: 0.1,
                ..Default::default()
            },
            temp_k: 293.15,
            ..Default::default()
        }
    }

    #[test]
    fn redox_battery_faraday_lorentz_passivity_depletion_and_dt10_stability() {
        let mut asm = StructuralAssembly::new(AssemblyId::new(1, 1), 0.0, 0.0, 10.0);
        let zn = asm
            .add_node(AssemblyNode {
                comp: MatterComp::from_pairs(&[(Element::Zn, 500.0)], 0.0, 0.8, BondPhase::Metallic),
                geom: PhysicalGeometry { volume_m3: 0.002, ..Default::default() },
                temp_k: 293.15,
                ..Default::default()
            })
            .unwrap();
        let cu = asm.add_node(copper_coil_node(600.0)).unwrap();
        let brine = asm
            .add_node(AssemblyNode {
                comp: MatterComp::from_pairs(
                    &[(Element::H, 100.0), (Element::O, 800.0), (Element::Na, 50.0), (Element::Cl, 50.0)],
                    0.0,
                    0.1,
                    BondPhase::IonicBrine,
                ),
                geom: PhysicalGeometry { volume_m3: 0.001, ..Default::default() },
                temp_k: 293.15,
                ..Default::default()
            })
            .unwrap();
        let fe = asm.add_node(iron_core_node(800.0)).unwrap();

        asm.bind(zn, cu, JointKind::ConductiveTouch, 0.1, 1000.0);
        asm.bind(cu, brine, JointKind::ConductiveTouch, 0.1, 1000.0);
        asm.bind(cu, fe, JointKind::AxleHinge, 0.1, 1000.0);
        asm.bind(cu, zn, JointKind::CompliantGap, 0.02, 50.0);

        let env = AssemblyEnv::default();
        let rep = asm.step_si(&env, 0.5);

        assert!(rep.circuit_current_a > 0.5, "redox cell must drive current: {}", rep.circuit_current_a);
        assert!(asm.joints.iter().any(|j| j.kind == JointKind::CompliantGap && j.gap_closed));
        assert!(rep.em_pulse.is_some());
        assert!(asm.angular_vel_rad_s > 0.0, "Lorentz motor torque must spin rotor");
        assert!(asm.nodes[zn as usize].comp.oxidation > 0.0, "delivering current must oxidize anode");

        let balance_err = (rep.em_source_power_w - (rep.joule_heat_w + rep.em_mech_power_w)).abs();
        assert!(balance_err < 1e-4, "energy balance violated: err={balance_err}");
        assert!(rep.joule_heat_w >= 0.0);

        // Generator passivity & EXACT discrete-time Joule-energy conservation even at dt = 10.0s!
        let mut gen_asm = StructuralAssembly::new(AssemblyId::new(2, 1), 0.0, 0.0, 10.0);
        let c1 = gen_asm.add_node(copper_coil_node(100.0)).unwrap();
        let c2 = gen_asm.add_node(iron_core_node(100.0)).unwrap();
        gen_asm.bind(c1, c2, JointKind::ConductiveTouch, 0.1, 1000.0);
        gen_asm.bind(c1, c2, JointKind::AxleHinge, 0.1, 1000.0);
        gen_asm.rebuild_topology_cache();
        gen_asm.angular_vel_rad_s = 25.0;
        let ke_before = 0.5 * gen_asm.cache.moment_of_inertia_kg_m2 * 25.0 * 25.0;
        let t_before: f32 = gen_asm
            .nodes
            .iter()
            .map(|n| {
                let p = n.comp.derive_props(n.temp_k);
                n.temp_k * (p.mass_kg * p.specific_heat_j_kgk).max(10.0)
            })
            .sum();
        let gen_env = AssemblyEnv {
            ambient_temp_k: 293.15,
            solar_flux_w_m2: 0.0,
            ..Default::default()
        };
        let gen_rep = gen_asm.step_si(&gen_env, 10.0);
        let ke_after = 0.5 * gen_asm.cache.moment_of_inertia_kg_m2 * gen_asm.angular_vel_rad_s * gen_asm.angular_vel_rad_s;
        let t_after: f32 = gen_asm
            .nodes
            .iter()
            .map(|n| {
                let p = n.comp.derive_props(n.temp_k);
                n.temp_k * (p.mass_kg * p.specific_heat_j_kgk).max(10.0)
            })
            .sum();
        let deposited_j = (t_after - t_before).max(0.0);
        assert!(gen_rep.circuit_current_a < -0.1, "Faraday dynamo must induce current from spin");
        assert!(gen_rep.em_mech_power_w <= 0.0, "Generator must brake rotor, never self-accelerate!");
        assert!(
            gen_asm.angular_vel_rad_s >= 0.0 && gen_asm.angular_vel_rad_s < 25.0,
            "Analytical exponential EM integrator must never overshoot/oscillate at dt=10s (got {})",
            gen_asm.angular_vel_rad_s
        );
        assert!(
            deposited_j <= (ke_before - ke_after) + 1e-2,
            "Discrete-time Joule heat ({deposited_j} J) must never exceed lost rotor KE ({} J) at dt=10s!",
            ke_before - ke_after
        );
    }

    #[test]
    fn steam_cavity_pressure_produces_torque_and_cools_boiler_adiabatically() {
        let mut asm = StructuralAssembly::new(AssemblyId::new(3, 1), 0.0, 0.0, 10.0);
        let boiler = asm
            .add_node(AssemblyNode {
                comp: MatterComp::from_pairs(&[(Element::Fe, 2000.0)], 0.0, 0.8, BondPhase::Metallic),
                geom: PhysicalGeometry { volume_m3: 0.02, hollowness: 0.85, porosity: 0.0, ..Default::default() },
                temp_k: 480.0,
                cavity_fluid: MatterComp::from_pairs(
                    &[(Element::H, 20.0), (Element::O, 160.0)],
                    0.0,
                    0.1,
                    BondPhase::IonicBrine,
                ),
                strain_m: 0.0,
            })
            .unwrap();
        let rotor = asm.add_node(iron_core_node(1000.0)).unwrap();
        asm.bind(boiler, rotor, JointKind::SealedCavity, 0.2, 5000.0);
        asm.bind(boiler, rotor, JointKind::AxleHinge, 0.2, 5000.0);

        // Set ambient == boiler temp (zero Newton cooling!) so cooling proves genuine First Law work extraction
        let env = AssemblyEnv {
            ambient_temp_k: 480.0,
            solar_flux_w_m2: 0.0,
            ..Default::default()
        };
        let before_t = asm.nodes[0].temp_k;
        let rep = asm.step_si(&env, 1.0);
        assert!(rep.cavity_pressure_pa > ATM_PRESSURE_PA * 2.0);
        assert!(rep.thermal_torque_n_m > 0.1);
        assert!(asm.angular_vel_rad_s > 0.0);
        assert!(
            asm.nodes[0].temp_k < before_t,
            "extracting work at zero ambient cooling must strictly cool boiler (First Law)"
        );
    }

    #[test]
    fn flexible_tether_tension_holds_moderate_load_and_snaps_on_overload() {
        let mut asm = StructuralAssembly::new(AssemblyId::new(4, 1), 0.0, 0.0, 10.0);
        let rope_a = asm
            .add_node(AssemblyNode {
                comp: MatterComp::from_pairs(
                    &[(Element::C, 200.0), (Element::H, 30.0), (Element::O, 200.0)],
                    0.05,
                    0.75,
                    BondPhase::MolecularOrg,
                ),
                geom: PhysicalGeometry {
                    volume_m3: 0.0005,
                    eccentricity: 0.9,
                    helicity: 0.8,
                    anisotropic_tensile: 0.9,
                    ..Default::default()
                },
                temp_k: 293.15,
                ..Default::default()
            })
            .unwrap();
        let anchor = asm.add_node(iron_core_node(1000.0)).unwrap();
        asm.bind(rope_a, anchor, JointKind::FlexibleTether, 1.0, 1500.0);

        let mild = asm.step_si(&AssemblyEnv { tether_stretch_m: 1.05, ..Default::default() }, 0.5);
        assert!(mild.max_tether_tension_n > 50.0);
        assert_eq!(mild.tethers_snapped, 0);

        let overload = asm.step_si(&AssemblyEnv { tether_stretch_m: 50.0, ..Default::default() }, 0.5);
        assert_eq!(overload.tethers_snapped, 1);
        assert!(asm.joints[0].snapped);
    }

    #[test]
    fn solid_rock_sinks_hollow_hull_floats_and_2d_heading_motion_works() {
        // Solid iron/stone MUST sink (not float like cork!)
        let mut rock = StructuralAssembly::new(AssemblyId::new(50, 1), 0.0, 0.0, 10.0);
        let rock_comp = MatterComp::from_pairs(&[(Element::Fe, 700.0), (Element::O, 300.0)], 0.9, 0.8, BondPhase::CovalentNetwork);
        rock.add_node(AssemblyNode {
            comp: rock_comp,
            geom: PhysicalGeometry::from_matter(&rock_comp, 293.15),
            temp_k: 293.15,
            ..Default::default()
        });
        let water_env = AssemblyEnv { water_depth_m: 3.0, terrain_elev_m: 10.0, ..Default::default() };
        let rrep = rock.step_si(&water_env, 1.0);
        assert!(!rrep.is_floating, "solid dense rock must sink in water");

        // Hollow wooden hull floats on deep water and can steer in -X/+Y (2D signed velocity)
        let mut boat = StructuralAssembly::new(AssemblyId::new(5, 1), 10.0, 10.0, 10.0);
        boat.add_node(AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::C, 15000.0), (Element::O, 15000.0)], 0.1, 0.7, BondPhase::MolecularOrg),
            geom: PhysicalGeometry { volume_m3: 0.25, hollowness: 0.9, porosity: 0.05, ..Default::default() },
            temp_k: 293.15,
            ..Default::default()
        });
        let steer_env = AssemblyEnv {
            water_depth_m: 3.0,
            terrain_elev_m: 10.0,
            external_thrust_n: 80.0,
            thrust_heading_rad: 2.356, // Northwest (-X, +Y)
            ..Default::default()
        };
        let brep = boat.step_si(&steer_env, 1.0);
        assert!(brep.is_floating);
        assert!(boat.vx_m_s < -0.5 && boat.vy_m_s > 0.5, "2D assembly must accelerate in arbitrary headings");

        // Lightweight cambered wing lifts off above terrain when propelled past stall speed
        let mut flyer = StructuralAssembly::new(AssemblyId::new(6, 1), 0.0, 0.0, 10.0);
        flyer.add_node(AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::Al, 12000.0)], 0.0, 0.8, BondPhase::Metallic),
            geom: PhysicalGeometry {
                volume_m3: 0.5,
                eccentricity: 0.95,
                curvature: 0.45,
                hollowness: 0.9,
                edge_radius_m: 0.01,
                porosity: 0.0,
                ..Default::default()
            },
            temp_k: 293.15,
            ..Default::default()
        });
        flyer.vx_m_s = 22.0;
        let air_env = AssemblyEnv {
            terrain_elev_m: 10.0,
            external_thrust_n: 120.0,
            angle_of_attack_rad: 0.12,
            ..Default::default()
        };
        let mut lifted = false;
        for _ in 0..5 {
            let frep = flyer.step_si(&air_env, 0.5);
            if frep.is_airborne {
                lifted = true;
            }
        }
        assert!(lifted, "cambered wing at 22 m/s should climb above terrain (z={})", flyer.z_m);
    }

    #[test]
    fn buoyant_assembly_stepped_at_10s_does_not_launch_airborne() {
        let mut hull = StructuralAssembly::new(AssemblyId::new(9, 1), 0.0, 0.0, 10.0);
        hull.add_node(AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::C, 1200.0), (Element::O, 800.0)], 0.0, 0.1, BondPhase::MolecularOrg),
            geom: PhysicalGeometry {
                volume_m3: 0.4,
                hollowness: 0.85,
                porosity: 0.02,
                ..Default::default()
            },
            temp_k: 293.15,
            ..Default::default()
        });
        let env = AssemblyEnv {
            terrain_elev_m: 10.0,
            water_depth_m: 3.0,
            ..Default::default()
        };
        for _ in 0..5 {
            let _ = hull.step_si(&env, 10.0);
            assert!(
                hull.z_m <= env.terrain_elev_m + env.water_depth_m + 0.5,
                "buoyant hull must settle at waterline, never fire to 800m (got z={})",
                hull.z_m
            );
        }
    }
}
