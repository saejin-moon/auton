//! Optional `wgpu`/WGSL compute backend for CA physics and reactive agent execution.
//!
//! Zero `unsafe` code is permitted in this crate.

mod engine;
mod executor;
mod types;

pub use engine::GpuEngine;
pub use types::{
    AUTO_GPU_MIN_AGENTS, AUTO_GPU_MIN_GRID_WIDTH, AgentBodyFlags, AgentStepParams, BackendMode,
    CHUNK_DIM, CHUNK_TILES, CaBaseTile, CaChunkMeta, CaChunkPeak, CaStepOutput, CaStepParams,
    CaTileState, GPU_HOT_AGENT_SIZE, GpuCapabilities, GpuError, GpuHotAgent, NO_NEIGHBOR_SLOT,
    should_use_gpu,
};
