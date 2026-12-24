use crate::element::{BondPhase, MatterComp};
use crate::geometry::PhysicalGeometry;
pub use auton_core::{AssemblyId, AssemblyMarker};
use auton_core::math::{clamp_finite, cosf, expf, sinf};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_ASSEMBLY_NODES: usize = 64;
pub const MAX_ASSEMBLY_JOINTS: usize = 128;
pub const GRAVITY_M_S2: f32 = 9.80665;
pub const AIR_DENSITY_KG_M3: f32 = 1.225;
pub const WATER_DENSITY_KG_M3: f32 = 1000.0;
pub const ATM_PRESSURE_PA: f32 = 101_325.0;
pub const GAS_CONSTANT_R: f32 = 8.31446;
pub const FARADAY_C_MOL: f32 = 96_485.33;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssemblyError {
    NodeCapacityExceeded,
    JointCapacityExceeded,
    InvalidNodeIndex { index: u8 },
    SelfLoopJoint { index: u8 },
    NonFiniteParameter(&'static str),
}

impl fmt::Display for AssemblyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeCapacityExceeded => {
                write!(f, "assembly node capacity exceeded ({MAX_ASSEMBLY_NODES})")
            }
            Self::JointCapacityExceeded => {
                write!(f, "assembly joint capacity exceeded ({MAX_ASSEMBLY_JOINTS})")
            }
            Self::InvalidNodeIndex { index } => {
                write!(f, "invalid assembly node index {index}")
            }
            Self::SelfLoopJoint { index } => {
                write!(f, "self-loop joint on node {index} is not allowed")
            }
            Self::NonFiniteParameter(name) => {
                write!(f, "non-finite or invalid assembly parameter: {name}")
            }
        }
    }
}

impl std::error::Error for AssemblyError {}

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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AssemblyNode {
    pub comp: MatterComp,
    pub geom: PhysicalGeometry,
    pub temp_k: f32,
    pub cavity_fluid: MatterComp,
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

/// cached physical parameters rebuilt only on topology/geometry changes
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

/// damped em pulse emitted on rapid di/dt
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EmWavePulse {
    pub origin_x_m: f32,
    pub origin_y_m: f32,
    pub freq_bin: u8,
    pub amplitude: f32,
    pub payload_u64: u64,
}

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

/// sparse multi-node assembly stored in a slot pool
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

impl StructuralAssembly {
    pub fn new(id: AssemblyId, x_m: f32, y_m: f32, z_m: f32) -> Self {
        Self {
            id,
            nodes: Vec::new(),
            joints: Vec::new(),
            x_m: clamp_finite(x_m, -1e9, 1e9),
            y_m: clamp_finite(y_m, -1e9, 1e9),
            z_m: clamp_finite(z_m, -1e9, 1e9),
            vx_m_s: 0.0,
            vy_m_s: 0.0,
            vz_m_s: 0.0,
            angular_vel_rad_s: 0.0,
            circuit_current_a: 0.0,
            topology_dirty: true,
            cache: AssemblyTopologyCache::default(),
        }
    }

    pub fn try_add_node(&mut self, node: AssemblyNode) -> Result<u8, AssemblyError> {
        if self.nodes.len() >= MAX_ASSEMBLY_NODES {
            return Err(AssemblyError::NodeCapacityExceeded);
        }
        let idx = self.nodes.len() as u8;
        self.nodes.push(node);
        self.topology_dirty = true;
        Ok(idx)
    }

    pub fn try_bind(
        &mut self,
        a: u8,
        b: u8,
        kind: JointKind,
        rest_length_m: f32,
        stiffness_n_m: f32,
    ) -> Result<(), AssemblyError> {
        let n = self.nodes.len();
        if (a as usize) >= n {
            return Err(AssemblyError::InvalidNodeIndex { index: a });
        }
        if (b as usize) >= n {
            return Err(AssemblyError::InvalidNodeIndex { index: b });
        }
        if a == b {
            return Err(AssemblyError::SelfLoopJoint { index: a });
        }
        if !rest_length_m.is_finite() || rest_length_m < 0.0 {
            return Err(AssemblyError::NonFiniteParameter("rest_length_m"));
        }
        if !stiffness_n_m.is_finite() || stiffness_n_m < 0.0 {
            return Err(AssemblyError::NonFiniteParameter("stiffness_n_m"));
        }
        if self.joints.len() >= MAX_ASSEMBLY_JOINTS {
            return Err(AssemblyError::JointCapacityExceeded);
        }
        self.joints.push(AssemblyJoint {
            a,
            b,
            kind,
            rest_length_m,
            stiffness_n_m,
            gap_closed: false,
            snapped: false,
        });
        self.topology_dirty = true;
        Ok(())
    }

    pub fn pop_node(&mut self) -> Option<AssemblyNode> {
        let popped = self.nodes.pop()?;
        let new_len = self.nodes.len() as u8;
        self.joints.retain(|j| j.a < new_len && j.b < new_len);
        self.topology_dirty = true;
        Some(popped)
    }

    pub fn validate(&self) -> Result<(), AssemblyError> {
        if self.nodes.len() > MAX_ASSEMBLY_NODES {
            return Err(AssemblyError::NodeCapacityExceeded);
        }
        if self.joints.len() > MAX_ASSEMBLY_JOINTS {
            return Err(AssemblyError::JointCapacityExceeded);
        }
        let n = self.nodes.len();
        for j in &self.joints {
            if (j.a as usize) >= n {
                return Err(AssemblyError::InvalidNodeIndex { index: j.a });
            }
            if (j.b as usize) >= n {
                return Err(AssemblyError::InvalidNodeIndex { index: j.b });
            }
            if j.a == j.b {
                return Err(AssemblyError::SelfLoopJoint { index: j.a });
            }
            if !j.rest_length_m.is_finite() || j.rest_length_m < 0.0 {
                return Err(AssemblyError::NonFiniteParameter("rest_length_m"));
            }
            if !j.stiffness_n_m.is_finite() || j.stiffness_n_m < 0.0 {
                return Err(AssemblyError::NonFiniteParameter("stiffness_n_m"));
            }
        }
        for (val, name) in [
            (self.x_m, "x_m"),
            (self.y_m, "y_m"),
            (self.z_m, "z_m"),
            (self.vx_m_s, "vx_m_s"),
            (self.vy_m_s, "vy_m_s"),
            (self.vz_m_s, "vz_m_s"),
            (self.angular_vel_rad_s, "angular_vel_rad_s"),
            (self.circuit_current_a, "circuit_current_a"),
        ] {
            if !val.is_finite() {
                return Err(AssemblyError::NonFiniteParameter(name));
            }
        }
        for node in &self.nodes {
            if !node.temp_k.is_finite() {
                return Err(AssemblyError::NonFiniteParameter("node.temp_k"));
            }
            if !node.strain_m.is_finite() {
                return Err(AssemblyError::NonFiniteParameter("node.strain_m"));
            }
        }
        Ok(())
    }

    pub fn rebuild_topology_cache(&mut self) {
        let n = self.nodes.len();
        let mut cache = AssemblyTopologyCache::default();
        if n == 0 {
            self.cache = cache;
            self.topology_dirty = false;
            return;
        }

        let mut total_mass = 0.0f32;
        let mut displaced_vol = 0.0f32;
        let mut inertia = 0.0f32;
        let mut wing_area = 0.0f32;
        let mut lift_cl_acc = 0.0f32;
        let mut drag_cd_acc = 0.0f32;
        let mut roll_mu_acc = 0.0f32;
        let mut has_brine = false;
        let mut max_e0 = f32::NEG_INFINITY;
        let mut min_e0 = f32::INFINITY;
        let mut anode_idx = 0u8;
        let mut has_anode = false;
        let mut max_perm = 1.0f32;
        let mut optical_gain = 1.0f32;

        for (i, node) in self.nodes.iter().enumerate() {
            let p = node.comp.derive_props(node.temp_k);
            let m = p.mass_kg.max(0.0);
            total_mass += m;
            let l = node.geom.characteristic_length_m();
            inertia += m * (l * l).max(0.01);

            let solid_vol = if p.density_kg_m3 > 0.0 {
                m / p.density_kg_m3
            } else {
                0.0
            };
            let hull_vol = node.geom.volume_m3.max(solid_vol)
                * (1.0 + node.geom.hollowness.clamp(0.0, 0.95) * 4.0);
            displaced_vol += hull_vol;

            let area = node.geom.planform_area_m2();
            wing_area += area;
            lift_cl_acc += area * node.geom.aero_lift_coeff(0.08);
            drag_cd_acc += area * (0.35 + 0.8 * (1.0 - node.geom.eccentricity.clamp(0.0, 1.0)));
            roll_mu_acc += node.geom.rolling_resistance_coeff(0.35);

            if node.comp.bond == BondPhase::IonicBrine
                || (node.cavity_fluid.total_grams() > 0.0
                    && (node.cavity_fluid.bond == BondPhase::IonicBrine
                        || node.cavity_fluid.ids.iter().any(|&el| {
                            el == crate::element::Element::Na as u8
                                || el == crate::element::Element::Cl as u8
                                || el == crate::element::Element::K as u8
                        })))
            {
                has_brine = true;
            }
            if node.comp.bond == BondPhase::Metallic {
                if p.redox_potential_v > max_e0 {
                    max_e0 = p.redox_potential_v;
                }
                if p.redox_potential_v < min_e0 {
                    min_e0 = p.redox_potential_v;
                    anode_idx = i as u8;
                    has_anode = true;
                }
            }
            if p.relative_permeability > max_perm {
                max_perm = p.relative_permeability;
            }
            if node.comp.bond == BondPhase::CovalentNetwork && node.geom.curvature > 0.25 {
                optical_gain += node.geom.curvature * 1.5;
            }
        }

        cache.total_mass_kg = clamp_finite(total_mass, 0.0, 1e9);
        cache.displaced_water_mass_kg = clamp_finite(displaced_vol * WATER_DENSITY_KG_M3, 0.0, 1e9);
        cache.moment_of_inertia_kg_m2 = clamp_finite(inertia.max(0.05), 0.05, 1e9);
        cache.effective_wing_area_m2 = clamp_finite(wing_area, 0.0, 1e4);
        cache.effective_lift_cl = if wing_area > 0.0 {
            clamp_finite(lift_cl_acc / wing_area, -2.5, 2.5)
        } else {
            0.0
        };
        cache.effective_drag_cd = if wing_area > 0.0 {
            clamp_finite(drag_cd_acc / wing_area, 0.05, 2.5)
        } else {
            0.8
        };
        cache.effective_rolling_mu_base = clamp_finite(roll_mu_acc / (n as f32), 0.005, 1.5);
        cache.has_anode = has_anode;
        cache.anode_node_idx = anode_idx;
        cache.optical_focus_gain = clamp_finite(optical_gain, 1.0, 20.0);

        // collect joints and build conductive adjacency graph
        let mut adj = vec![Vec::<usize>::new(); n];
        let mut res_sum = 0.0f32;
        for j in &self.joints {
            if j.snapped {
                continue;
            }
            let a = j.a as usize;
            let b = j.b as usize;
            if a >= n || b >= n {
                continue;
            }
            match j.kind {
                JointKind::AxleHinge => cache.has_axle = true,
                JointKind::SealedCavity => {
                    let vol = self.nodes[a].geom.volume_m3.max(1e-4)
                        + self.nodes[b].geom.volume_m3.max(1e-4);
                    cache.sealed_cavity_vol_m3 += vol;
                    cache.piston_area_m2 += self.nodes[b].geom.planform_area_m2().max(1e-4);
                }
                JointKind::CompliantGap => {
                    cache.has_compliant_gap = true;
                    cache.gap_actuation_current_a = 0.5;
                    if j.gap_closed {
                        adj[a].push(b);
                        adj[b].push(a);
                    }
                }
                JointKind::ConductiveTouch => {
                    adj[a].push(b);
                    adj[b].push(a);
                    res_sum += 0.25;
                }
                JointKind::Rigid | JointKind::FlexibleTether => {}
            }
        }

        // largest connected conductive component
        let mut visited = vec![false; n];
        let mut max_comp = 0usize;
        for start in 0..n {
            if visited[start] || adj[start].is_empty() {
                continue;
            }
            let mut stack = vec![start];
            visited[start] = true;
            let mut comp_sz = 0usize;
            while let Some(u) = stack.pop() {
                comp_sz += 1;
                for &v in &adj[u] {
                    if !visited[v] {
                        visited[v] = true;
                        stack.push(v);
                    }
                }
            }
            if comp_sz > max_comp {
                max_comp = comp_sz;
            }
        }

        cache.conductive_node_count = max_comp.min(255) as u8;
        cache.has_conductive_loop = max_comp >= 2;
        cache.total_resistance_ohm = clamp_finite(res_sum.max(0.5), 0.1, 1e6);
        if cache.has_conductive_loop && has_brine && max_e0 > min_e0 {
            cache.open_circuit_emf_v = clamp_finite(max_e0 - min_e0, 0.0, 6.0);
        } else {
            cache.open_circuit_emf_v = 0.0;
        }
        if cache.has_conductive_loop && max_perm > 10.0 {
            cache.em_coupling_k = clamp_finite(0.05 * (max_perm / 200.0).min(2.0), 0.0, 1.0);
        }

        let base_len = (self.nodes[0].geom.characteristic_length_m()).max(0.05);
        cache.acoustic_fundamental_hz = clamp_finite(343.0 / (2.0 * base_len), 20.0, 20_000.0);

        self.cache = cache;
        self.topology_dirty = false;
    }

    pub fn step_si(&mut self, env: &AssemblyEnv, dt_s: f32) -> AssemblyStepReport {
        if self.topology_dirty {
            self.rebuild_topology_cache();
        }
        let dt = clamp_finite(dt_s, 0.01, 60.0);
        let amb_t = clamp_finite(env.ambient_temp_k, 50.0, 2000.0);
        let terrain_elev = clamp_finite(env.terrain_elev_m, -12_000.0, 12_000.0);
        let terrain_slope = clamp_finite(env.terrain_slope_rad, -1.5, 1.5);
        let terrain_rough = clamp_finite(env.terrain_roughness, 0.0, 5.0);
        let water_depth = clamp_finite(env.water_depth_m, 0.0, 12_000.0);
        let water_flow = clamp_finite(env.water_flow_m_s, -100.0, 100.0);
        let wind_speed = clamp_finite(env.wind_speed_m_s, -200.0, 200.0);
        let ext_torque = clamp_finite(env.external_torque_n_m, -1e6, 1e6);
        let ext_thrust = clamp_finite(env.external_thrust_n, -1e6, 1e6);
        let heading = clamp_finite(env.thrust_heading_rad, -100.0, 100.0);
        let aoa = clamp_finite(env.angle_of_attack_rad, -1.5, 1.5);
        let tether_stretch = clamp_finite(env.tether_stretch_m, 0.0, 1e3);

        let mut report = AssemblyStepReport::default();
        let mass = self.cache.total_mass_kg.max(1e-3);
        let inertia = self.cache.moment_of_inertia_kg_m2.max(0.05);

        // exponential thermal relaxation + carnot-bounded steam cavity work
        let mut cavity_p = ATM_PRESSURE_PA;
        let mut thermal_torque = 0.0f32;
        if self.cache.sealed_cavity_vol_m3 > 0.0 && !self.nodes.is_empty() {
            let boiler_idx = self
                .joints
                .iter()
                .find(|j| !j.snapped && j.kind == JointKind::SealedCavity)
                .map(|j| j.a as usize)
                .filter(|&i| i < self.nodes.len())
                .unwrap_or(0);
            let t_boiler = clamp_finite(self.nodes[boiler_idx].temp_k, 50.0, 5000.0);
            let moles = (self.nodes[boiler_idx].cavity_fluid.mass_kg() / 0.018).max(0.05);
            let p_ideal = (moles * GAS_CONSTANT_R * t_boiler)
                / self.cache.sealed_cavity_vol_m3.max(1e-4);
            cavity_p = clamp_finite(p_ideal, ATM_PRESSURE_PA, 1e8);
            let delta_p = (cavity_p - ATM_PRESSURE_PA).max(0.0);
            if delta_p > 0.0 && t_boiler > amb_t {
                let carnot = clamp_finite(1.0 - amb_t / t_boiler, 0.0, 0.85);
                let work_torque = delta_p * self.cache.piston_area_m2 * 0.05 * carnot;
                thermal_torque = clamp_finite(work_torque, 0.0, 1e5);
                // first-law cooling proportional to extracted work
                let cooling_k = clamp_finite((thermal_torque * dt) / (mass * 450.0).max(1.0), 0.0, (t_boiler - amb_t).max(0.0));
                self.nodes[boiler_idx].temp_k = clamp_finite(t_boiler - cooling_k, amb_t, 5000.0);
            }
        }
        let relax = 1.0 - expf(-0.02 * dt);
        for node in &mut self.nodes {
            let cur = clamp_finite(node.temp_k, 50.0, 5000.0);
            node.temp_k = clamp_finite(cur + (amb_t - cur) * relax, 50.0, 5000.0);
        }
        report.cavity_pressure_pa = cavity_p;
        report.thermal_torque_n_m = thermal_torque;

        // passive closed-form rotor + em circuit integration
        let prev_i = clamp_finite(self.circuit_current_a, -1e4, 1e4);
        let emf = self.cache.open_circuit_emf_v;
        let r_ohm = self.cache.total_resistance_ohm.max(0.1);
        let k = self.cache.em_coupling_k;
        let omega0 = clamp_finite(self.angular_vel_rad_s, -1e4, 1e4);

        let total_torque = ext_torque + thermal_torque;
        let b_damp = 0.05 + if self.cache.has_conductive_loop { (k * k) / r_ohm } else { 0.0 };
        let tau_drive = total_torque + if self.cache.has_conductive_loop { (k * emf) / r_ohm } else { 0.0 };
        let decay = expf(-(b_damp / inertia) * dt);
        let omega_eq = if b_damp > 1e-6 { tau_drive / b_damp } else { omega0 };
        let omega1 = if b_damp > 1e-6 {
            clamp_finite(omega_eq + (omega0 - omega_eq) * decay, -1e4, 1e4)
        } else {
            clamp_finite(omega0 + (tau_drive / inertia) * dt, -1e4, 1e4)
        };
        self.angular_vel_rad_s = omega1;

        let omega_avg = 0.5 * (omega0 + omega1);
        let current = if self.cache.has_conductive_loop {
            clamp_finite((emf - k * omega_avg) / r_ohm, -1e4, 1e4)
        } else {
            0.0
        };
        self.circuit_current_a = current;
        let joule_w = clamp_finite(current * current * r_ohm, 0.0, 1e8);
        let mech_w = clamp_finite(k * current * omega_avg, -1e8, 1e8);
        report.circuit_current_a = current;
        report.joule_heat_w = joule_w;
        report.em_mech_power_w = mech_w;
        report.em_source_power_w = clamp_finite(joule_w + mech_w, -1e8, 1e8);

        // compliant gap relay actuation and em pulse on rapid di/dt
        let di_dt = (current - prev_i).abs() / dt;
        if self.cache.has_compliant_gap {
            let close = current.abs() >= self.cache.gap_actuation_current_a;
            for j in &mut self.joints {
                if j.kind == JointKind::CompliantGap {
                    j.gap_closed = close;
                }
            }
        }
        if di_dt > 1.0 {
            report.em_pulse = Some(EmWavePulse {
                origin_x_m: self.x_m,
                origin_y_m: self.y_m,
                freq_bin: ((di_dt.min(255.0)) as u8).max(1),
                amplitude: clamp_finite(di_dt * 0.1, 0.0, 100.0),
                payload_u64: self.id.to_u64(),
            });
        }

        // hookean tether tension; snaps above 5000 n
        let mut max_tension = 0.0f32;
        let mut snapped_count = 0u32;
        for j in &mut self.joints {
            if j.kind == JointKind::FlexibleTether && !j.snapped && tether_stretch > 0.0 {
                let tension = clamp_finite(j.stiffness_n_m * tether_stretch, 0.0, 1e8);
                if tension > max_tension {
                    max_tension = tension;
                }
                if tension > 5_000.0 {
                    j.snapped = true;
                    snapped_count += 1;
                }
            }
        }
        report.max_tether_tension_n = max_tension;
        report.tethers_snapped = snapped_count;

        // sub-stepped 3d kinematics
        let substeps = ((dt / 0.5).ceil() as usize).clamp(1, 10);
        let h = dt / (substeps as f32);
        let water_surface_z = terrain_elev + water_depth;
        let mut last_buoy = 0.0f32;
        let mut last_lift = 0.0f32;
        let mut last_drag = 0.0f32;
        let mut floating = false;
        let mut airborne = false;

        let cos_h = cosf(heading);
        let sin_h = sinf(heading);

        for _ in 0..substeps {
            let z = clamp_finite(self.z_m, terrain_elev - 10.0, 50_000.0);
            let sub_frac = if water_depth > 0.0 && z < water_surface_z {
                clamp_finite((water_surface_z - z) / water_depth.max(0.5), 0.0, 1.0)
            } else {
                0.0
            };
            let buoy = self.cache.displaced_water_mass_kg * GRAVITY_M_S2 * sub_frac;
            let weight = mass * GRAVITY_M_S2;
            let rho_air = AIR_DENSITY_KG_M3 * expf(-z.max(0.0) / 8500.0);

            let rel_vx = self.vx_m_s - wind_speed;
            let rel_vy = self.vy_m_s;
            let speed_sq = clamp_finite(rel_vx * rel_vx + rel_vy * rel_vy, 0.0, 1e6);
            let drag = 0.5 * rho_air * speed_sq * self.cache.effective_drag_cd * self.cache.effective_wing_area_m2;
            let lift_cl = self.cache.effective_lift_cl * (aoa / 0.08).clamp(-2.0, 2.0);
            let lift = 0.5 * rho_air * speed_sq * lift_cl * self.cache.effective_wing_area_m2;

            let mut fx = ext_thrust * cos_h;
            let mut fy = ext_thrust * sin_h;
            let fz = buoy + lift - weight;

            if speed_sq > 1e-4 {
                let speed = speed_sq.sqrt();
                fx -= drag * (rel_vx / speed);
                fy -= drag * (rel_vy / speed);
            }
            if sub_frac > 0.0 {
                fx += (water_flow - self.vx_m_s) * 20.0 * sub_frac;
            }
            // ground rolling resistance and slope
            let on_ground = z <= terrain_elev + 0.01;
            if on_ground {
                let mu = if self.cache.has_axle {
                    self.cache.effective_rolling_mu_base * 0.25
                } else {
                    self.cache.effective_rolling_mu_base
                } * (0.5 + terrain_rough);
                let normal = (weight - lift).max(0.0);
                let fric = mu * normal;
                let spd = (self.vx_m_s * self.vx_m_s + self.vy_m_s * self.vy_m_s).sqrt();
                if spd > 1e-4 {
                    fx -= fric * (self.vx_m_s / spd);
                    fy -= fric * (self.vy_m_s / spd);
                }
                fx -= weight * sinf(terrain_slope);
            }

            self.vx_m_s = clamp_finite(self.vx_m_s + (fx / mass) * h, -500.0, 500.0);
            self.vy_m_s = clamp_finite(self.vy_m_s + (fy / mass) * h, -500.0, 500.0);
            self.vz_m_s = clamp_finite(self.vz_m_s + (fz / mass) * h, -200.0, 200.0);

            self.x_m = clamp_finite(self.x_m + self.vx_m_s * h, -1e9, 1e9);
            self.y_m = clamp_finite(self.y_m + self.vy_m_s * h, -1e9, 1e9);
            self.z_m = clamp_finite(self.z_m + self.vz_m_s * h, terrain_elev, 50_000.0);

            if self.z_m <= terrain_elev {
                self.z_m = terrain_elev;
                if self.vz_m_s < 0.0 {
                    self.vz_m_s = 0.0;
                }
            }
            // damp vertical launch impulse when floating
            if water_depth > 0.0 && buoy >= weight && self.z_m > water_surface_z {
                self.z_m = water_surface_z;
                self.vz_m_s = self.vz_m_s.min(0.0);
            }

            last_buoy = buoy;
            last_lift = lift;
            last_drag = drag;
            floating = water_depth > 0.0 && sub_frac > 0.0 && buoy >= weight * 0.95;
            airborne = self.z_m > terrain_elev.max(water_surface_z) + 0.5 && lift > weight * 0.5;
        }

        report.buoyant_force_n = clamp_finite(last_buoy, 0.0, 1e9);
        report.lift_force_n = clamp_finite(last_lift, -1e9, 1e9);
        report.drag_force_n = clamp_finite(last_drag, 0.0, 1e9);
        report.is_floating = floating;
        report.is_airborne = airborne;
        report
    }
}
