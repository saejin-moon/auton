//! public types, constants, flags, and validation for auton-gpu

use auton_core::Tick;
use bytemuck::{Pod, Zeroable};
use std::fmt;
use std::mem::size_of;

pub const CHUNK_DIM: usize = 32;
pub const CHUNK_TILES: usize = CHUNK_DIM * CHUNK_DIM;
/// auto mode switches to gpu at or above this grid width
pub const AUTO_GPU_MIN_GRID_WIDTH: u16 = 4096;
/// auto mode switches to gpu at or above this agent count
pub const AUTO_GPU_MIN_AGENTS: usize = 25_000;
pub const GPU_HOT_AGENT_SIZE: usize = 64;
/// sentinel for no active neighbor chunk in [`CaChunkMeta`]
pub const NO_NEIGHBOR_SLOT: u32 = u32::MAX;

#[derive(Debug, Clone, PartialEq)]
pub enum GpuError {
    InvalidBackendMode { value: String },
    /// distinct from Ok(None) (no hardware adapter found)
    AdapterRequestFailed(String),
    DeviceRequestFailed(String),
    ShaderValidationFailed(String),
    BufferLimitExceeded {
        label: &'static str,
        required_bytes: u64,
        max_bytes: u64,
    },
    WorkgroupLimitExceeded {
        label: &'static str,
        requested: u32,
        max: u32,
    },
    /// overflows u32 count or u64 byte size
    ChunkCountOverflow { count: usize },
    /// overflows u32 count or u64 byte size
    AgentCountOverflow { count: usize },
    MismatchedCaSlices {
        chunks: usize,
        base_tiles: usize,
        ca_in: usize,
        ca_out: usize,
    },
    InvalidNeighborSlot {
        chunk_slot: u32,
        neighbor_slot: u32,
        chunk_count: u32,
    },
    InvalidGridDimensions { width: u32, height: u32 },
    InvalidStepParam { name: &'static str, value: f32 },
    InvalidWakePeriod { wake_period: u32 },
    NonFiniteInput { field: &'static str },
    BufferMapFailed { label: &'static str, reason: String },
    DevicePollFailed(String),
    InternalBufferUninitialized { label: &'static str },
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBackendMode { value } => {
                write!(f, "invalid backend mode {value:?}; expected auto|cpu|gpu")
            }
            Self::AdapterRequestFailed(msg) => write!(f, "GPU adapter request failed: {msg}"),
            Self::DeviceRequestFailed(msg) => write!(f, "GPU device request failed: {msg}"),
            Self::ShaderValidationFailed(msg) => write!(f, "WGSL shader validation failed: {msg}"),
            Self::BufferLimitExceeded {
                label,
                required_bytes,
                max_bytes,
            } => write!(
                f,
                "buffer {label} requires {required_bytes} bytes, exceeding limit {max_bytes}"
            ),
            Self::WorkgroupLimitExceeded {
                label,
                requested,
                max,
            } => write!(
                f,
                "dispatch {label} requested {requested} workgroups, exceeding limit {max}"
            ),
            Self::ChunkCountOverflow { count } => {
                write!(f, "invalid or overflowing CA chunk count: {count}")
            }
            Self::AgentCountOverflow { count } => {
                write!(f, "invalid or overflowing agent count: {count}")
            }
            Self::MismatchedCaSlices {
                chunks,
                base_tiles,
                ca_in,
                ca_out,
            } => write!(
                f,
                "mismatched CA slice lengths: chunks={chunks}, base_tiles={base_tiles}, ca_in={ca_in}, ca_out={ca_out}"
            ),
            Self::InvalidNeighborSlot {
                chunk_slot,
                neighbor_slot,
                chunk_count,
            } => write!(
                f,
                "chunk {chunk_slot} references neighbor slot {neighbor_slot} out of range 0..{chunk_count}"
            ),
            Self::InvalidGridDimensions { width, height } => {
                write!(f, "grid dimensions must be >= 1, got {width}x{height}")
            }
            Self::InvalidStepParam { name, value } => {
                write!(f, "invalid step parameter {name}: {value}")
            }
            Self::InvalidWakePeriod { wake_period } => {
                write!(f, "wake_period must be >= 1, got {wake_period}")
            }
            Self::NonFiniteInput { field } => {
                write!(f, "non-finite floating-point value in {field}")
            }
            Self::BufferMapFailed { label, reason } => {
                write!(f, "failed to map readback buffer {label}: {reason}")
            }
            Self::DevicePollFailed(msg) => write!(f, "GPU device poll failed: {msg}"),
            Self::InternalBufferUninitialized { label } => {
                write!(f, "internal GPU buffer {label} was not initialized")
            }
        }
    }
}

impl std::error::Error for GpuError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackendMode {
    #[default]
    Auto,
    Cpu,
    /// caller decides fallback if [`crate::GpuEngine::try_new`] returns Ok(None)
    Gpu,
}

impl BackendMode {
    /// parses "auto" | "cpu" | "gpu", ascii case-insensitive
    pub fn parse(s: &str) -> Result<Self, GpuError> {
        if s.eq_ignore_ascii_case("auto") {
            Ok(Self::Auto)
        } else if s.eq_ignore_ascii_case("cpu") {
            Ok(Self::Cpu)
        } else if s.eq_ignore_ascii_case("gpu") {
            Ok(Self::Gpu)
        } else {
            Err(GpuError::InvalidBackendMode {
                value: s.to_string(),
            })
        }
    }
}

/// tuned against pcie readback latency for auto mode
#[inline]
pub fn should_use_gpu(mode: BackendMode, grid_width: u16, agents: usize) -> bool {
    match mode {
        BackendMode::Cpu => false,
        BackendMode::Gpu => true,
        BackendMode::Auto => grid_width >= AUTO_GPU_MIN_GRID_WIDTH || agents >= AUTO_GPU_MIN_AGENTS,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuCapabilities {
    pub adapter_name: String,
    pub max_storage_binding_bytes: u32,
    pub max_buffer_bytes: u64,
    pub max_workgroups_per_dim: u32,
    pub is_software_adapter: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaStepParams {
    pub tick: Tick,
    pub is_hour: bool,
    pub is_day: bool,
    pub ablate_pathogens: bool,
    pub seasonal_temp_offset_c: f32,
}

impl CaStepParams {
    pub fn validate(&self) -> Result<(), GpuError> {
        if !self.seasonal_temp_offset_c.is_finite() {
            return Err(GpuError::NonFiniteInput {
                field: "seasonal_temp_offset_c",
            });
        }
        Ok(())
    }
}

/// binding(1) in ca_step.wgsl
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct CaChunkMeta {
    pub nb_w: u32,
    pub nb_e: u32,
    pub nb_n: u32,
    pub nb_s: u32,
    pub crowd_seed: f32,
    pub still_active: u32,
    pub coord_x: u32,
    pub coord_y: u32,
}

const _: () = assert!(size_of::<CaChunkMeta>() == 32);

/// binding(2) in ca_step.wgsl
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct CaBaseTile {
    pub elev_m: f32,
    pub river_discharge: f32,
    pub temp_mean_c: f32,
    pub surface_moisture: f32,
    pub soil_npk: f32,
    pub biome_id: u32,
    pub rough_target: f32,
    pub _pad: f32,
}

const _: () = assert!(size_of::<CaBaseTile>() == 32);

/// binding(3)/binding(4) in ca_step.wgsl
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct CaTileState {
    pub water_depth_m: f32,
    pub temperature_c: f32,
    pub flora_kcal: f32,
    pub pathogen_load: f32,
    pub detritus_mass: f32,
    pub moisture_delta: f32,
    pub surface_roughness: f32,
    pub compaction: f32,
    pub elev_delta_m: f32,
    pub roof_occlusion: f32,
    pub _p0: f32,
    pub _p1: f32,
}

const _: () = assert!(size_of::<CaTileState>() == 48);

/// binding(5) in ca_step.wgsl
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq, Eq)]
pub struct CaChunkPeak {
    pub max_temp_bits: u32,
    pub max_temp_pos: u32,
    pub peak_path_bits: u32,
    pub peak_path_pos: u32,
}

const _: () = assert!(size_of::<CaChunkPeak>() == 16);

pub(crate) fn decode_ord_f32(ord: u32) -> Option<f32> {
    if ord == 0 {
        return None;
    }
    let bits = if (ord & 0x8000_0000) != 0 {
        ord ^ 0x8000_0000
    } else {
        !ord
    };
    let val = f32::from_bits(bits);
    if val.is_finite() { Some(val) } else { None }
}

impl CaChunkPeak {
    /// 0 means no sample recorded; non-finite values return None
    pub fn decode_max_temp_c(&self) -> Option<f32> {
        decode_ord_f32(self.max_temp_bits)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CaStepOutput {
    pub max_temp_c: f32,
    pub max_temp_pos: (u16, u16),
    pub peak_pathogen: f32,
    pub peak_pathogen_pos: (u16, u16),
    pub has_day_peaks: bool,
}

/// packed flags_stride bitfield in [`GpuHotAgent`]
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AgentBodyFlags(pub u32);

impl AgentBodyFlags {
    pub const ALIVE_BIT: u32 = 1 << 0;
    pub const HELD_ITEM_BIT: u32 = 1 << 1;
    pub const MOUNTED_BIT: u32 = 1 << 2;
    pub const PEER_NEARBY_BIT: u32 = 1 << 3;
    pub const PRIM_SHIFT: u32 = 4;
    pub const PRIM_MASK: u32 = 0x0F;
    pub const WAKE_PHASE_SHIFT: u32 = 8;
    pub const WAKE_PHASE_MASK: u32 = 0xFF;

    /// clears reserved upper bits [16..32]
    pub fn pack(
        alive: bool,
        held_item: bool,
        mounted: bool,
        has_peer_nearby: bool,
        active_prim: u8,
        wake_phase: u8,
    ) -> Self {
        let mut bits = 0u32;
        if alive {
            bits |= Self::ALIVE_BIT;
        }
        if held_item {
            bits |= Self::HELD_ITEM_BIT;
        }
        if mounted {
            bits |= Self::MOUNTED_BIT;
        }
        if has_peer_nearby {
            bits |= Self::PEER_NEARBY_BIT;
        }
        bits |= (u32::from(active_prim) & Self::PRIM_MASK) << Self::PRIM_SHIFT;
        bits |= (u32::from(wake_phase) & Self::WAKE_PHASE_MASK) << Self::WAKE_PHASE_SHIFT;
        Self(bits)
    }

    pub fn is_alive(self) -> bool {
        (self.0 & Self::ALIVE_BIT) != 0
    }

    pub fn has_held_item(self) -> bool {
        (self.0 & Self::HELD_ITEM_BIT) != 0
    }

    pub fn is_mounted(self) -> bool {
        (self.0 & Self::MOUNTED_BIT) != 0
    }

    pub fn has_peer_nearby(self) -> bool {
        (self.0 & Self::PEER_NEARBY_BIT) != 0
    }

    pub fn active_prim(self) -> u8 {
        ((self.0 >> Self::PRIM_SHIFT) & Self::PRIM_MASK) as u8
    }

    pub fn wake_phase(self) -> u8 {
        ((self.0 >> Self::WAKE_PHASE_SHIFT) & Self::WAKE_PHASE_MASK) as u8
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct GpuHotAgent {
    pub id_lo: u32,
    pub id_hi: u32,
    pub x_f32: f32,
    pub y_f32: f32,
    pub energy_kcal: f32,
    pub cap_kcal: f32,
    pub basal_kcal: f32,
    pub hydration: f32,
    pub hyd_loss: f32,
    pub core_temp_c: f32,
    pub thermal_pref_c: f32,
    pub thermal_span_c: f32,
    pub homeothermy: f32,
    pub integrity: f32,
    pub fatigue: f32,
    pub flags_stride: u32,
}

const _: () = assert!(size_of::<GpuHotAgent>() == GPU_HOT_AGENT_SIZE);

#[inline]
fn sanitize_finite(v: f32, fallback: f32) -> f32 {
    if !v.is_finite() {
        fallback
    } else if v == 0.0 {
        0.0
    } else {
        v
    }
}

impl GpuHotAgent {
    pub fn flags(&self) -> AgentBodyFlags {
        AgentBodyFlags(self.flags_stride)
    }

    pub fn set_flags(&mut self, flags: AgentBodyFlags) {
        self.flags_stride = flags.0;
    }

    pub fn all_fields_finite(&self) -> bool {
        self.x_f32.is_finite()
            && self.y_f32.is_finite()
            && self.energy_kcal.is_finite()
            && self.cap_kcal.is_finite()
            && self.basal_kcal.is_finite()
            && self.hydration.is_finite()
            && self.hyd_loss.is_finite()
            && self.core_temp_c.is_finite()
            && self.thermal_pref_c.is_finite()
            && self.thermal_span_c.is_finite()
            && self.homeothermy.is_finite()
            && self.integrity.is_finite()
            && self.fatigue.is_finite()
    }

    /// clamps pos to [0, width-1] x [0, height-1] and replaces non-finite vitals with 0
    pub fn sanitize_inplace(&mut self, width: u16, height: u16) -> Result<(), GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidGridDimensions {
                width: u32::from(width),
                height: u32::from(height),
            });
        }
        let max_x = f32::from(width - 1);
        let max_y = f32::from(height - 1);
        self.x_f32 = sanitize_finite(self.x_f32, 0.0).clamp(0.0, max_x);
        self.y_f32 = sanitize_finite(self.y_f32, 0.0).clamp(0.0, max_y);
        self.energy_kcal = sanitize_finite(self.energy_kcal, 0.0);
        self.cap_kcal = sanitize_finite(self.cap_kcal, 0.0);
        self.basal_kcal = sanitize_finite(self.basal_kcal, 0.0);
        self.hydration = sanitize_finite(self.hydration, 0.0);
        self.hyd_loss = sanitize_finite(self.hyd_loss, 0.0);
        self.core_temp_c = sanitize_finite(self.core_temp_c, 0.0);
        self.thermal_pref_c = sanitize_finite(self.thermal_pref_c, 0.0);
        self.thermal_span_c = sanitize_finite(self.thermal_span_c, 0.0);
        self.homeothermy = sanitize_finite(self.homeothermy, 0.0);
        self.integrity = sanitize_finite(self.integrity, 0.0);
        self.fatigue = sanitize_finite(self.fatigue, 0.0);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AgentStepParams {
    pub tick_lo: u32,
    pub width: u32,
    pub height: u32,
    pub dt_days: f32,
    pub max_stride_tiles: f32,
    pub seed_lo: u32,
    pub wake_period: u32,
}

impl AgentStepParams {
    pub fn validate(&self) -> Result<(), GpuError> {
        if self.width == 0 || self.height == 0 {
            return Err(GpuError::InvalidGridDimensions {
                width: self.width,
                height: self.height,
            });
        }
        if self.wake_period == 0 {
            return Err(GpuError::InvalidWakePeriod {
                wake_period: self.wake_period,
            });
        }
        if !self.dt_days.is_finite() || self.dt_days < 0.0 {
            return Err(GpuError::InvalidStepParam {
                name: "dt_days",
                value: self.dt_days,
            });
        }
        if !self.max_stride_tiles.is_finite() || self.max_stride_tiles < 0.0 {
            return Err(GpuError::InvalidStepParam {
                name: "max_stride_tiles",
                value: self.max_stride_tiles,
            });
        }
        Ok(())
    }
}
