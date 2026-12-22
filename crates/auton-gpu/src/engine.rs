//! Safe `wgpu` compute engine managing persistent CA and agent buffers.

use crate::executor::{ErrorScopeGuard, block_on};
use crate::types::{
    AgentStepParams, CHUNK_TILES, CaBaseTile, CaChunkMeta, CaChunkPeak, CaStepOutput, CaStepParams,
    CaTileState, GpuCapabilities, GpuError, GpuHotAgent, NO_NEIGHBOR_SLOT, decode_ord_f32,
};
use bytemuck::{Pod, Zeroable};
use std::mem::size_of;
use std::sync::mpsc;

const CA_WGSL: &str = include_str!("shaders/ca_step.wgsl");
const AGENT_WGSL: &str = include_str!("shaders/agent_body.wgsl");
const AGENT_WORKGROUP_SIZE: usize = 256;

// ---------------------------------------------------------------------------
// Shader uniform records
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct CaUniform {
    chunk_count: u32,
    is_hour: u32,
    is_day: u32,
    ablate_pathogens: u32,
    seasonal_temp_offset_c: f32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
}

const _: () = assert!(size_of::<CaUniform>() == 32);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct AgentUniform {
    agent_count: u32,
    tick_lo: u32,
    width: u32,
    height: u32,
    dt_days: f32,
    max_stride_tiles: f32,
    seed_lo: u32,
    wake_period: u32,
}

const _: () = assert!(size_of::<AgentUniform>() == 32);

// ---------------------------------------------------------------------------
// Persistent GPU buffer caches
// ---------------------------------------------------------------------------

struct CaBuffers {
    chunk_cap: usize,
    params: wgpu::Buffer,
    meta: wgpu::Buffer,
    base: wgpu::Buffer,
    ca_in: wgpu::Buffer,
    ca_out: wgpu::Buffer,
    peaks: wgpu::Buffer,
    staging_out: wgpu::Buffer,
    staging_peaks: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

struct AgentBuffers {
    agent_cap: usize,
    params: wgpu::Buffer,
    agents: wgpu::Buffer,
    wake_queue: wgpu::Buffer,
    wake_counter: wgpu::Buffer,
    staging_agents: wgpu::Buffer,
    staging_wakes: wgpu::Buffer,
    staging_counter: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

/// Safe `wgpu` compute backend managing persistent CA and agent buffers.
pub struct GpuEngine {
    device: wgpu::Device,
    queue: wgpu::Queue,
    caps: GpuCapabilities,
    ca_bgl: wgpu::BindGroupLayout,
    ca_pipeline: wgpu::ComputePipeline,
    agent_bgl: wgpu::BindGroupLayout,
    agent_pipeline: wgpu::ComputePipeline,
    ca_buffers: Option<CaBuffers>,
    agent_buffers: Option<AgentBuffers>,
}

impl GpuEngine {
    /// Probe a non-CPU Vulkan/Metal/DX12 GPU adapter.
    /// Returns `Ok(None)` cleanly if no hardware adapter is available.
    pub fn try_new() -> Result<Option<Self>, GpuError> {
        let instance = wgpu::Instance::default();
        let adapter = match block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })) {
            Ok(a) => a,
            Err(wgpu::RequestAdapterError::NotFound { .. }) => return Ok(None),
            Err(e) => return Err(GpuError::AdapterRequestFailed(e.to_string())),
        };

        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return Ok(None);
        }

        let adapter_limits = adapter.limits();
        let caps = GpuCapabilities {
            adapter_name: info.name,
            max_storage_binding_bytes: adapter_limits.max_storage_buffer_binding_size,
            max_buffer_bytes: adapter_limits.max_buffer_size,
            max_workgroups_per_dim: adapter_limits.max_compute_workgroups_per_dimension,
            is_software_adapter: info.device_type == wgpu::DeviceType::Cpu,
        };

        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("auton-gpu"),
            required_features: wgpu::Features::empty(),
            required_limits: adapter_limits,
            memory_hints: wgpu::MemoryHints::Performance,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| GpuError::DeviceRequestFailed(e.to_string()))?;

        // Build CA pipeline inside a validation error scope.
        let (ca_bgl, ca_pipeline) = create_ca_pipeline(&device)?;
        // Build agent pipeline inside a validation error scope.
        let (agent_bgl, agent_pipeline) = create_agent_pipeline(&device)?;

        Ok(Some(Self {
            device,
            queue,
            caps,
            ca_bgl,
            ca_pipeline,
            agent_bgl,
            agent_pipeline,
            ca_buffers: None,
            agent_buffers: None,
        }))
    }

    /// Inspect adapter limits and metadata.
    pub fn capabilities(&self) -> &GpuCapabilities {
        &self.caps
    }

    fn check_storage_buffer_size(&self, label: &'static str, bytes: u64) -> Result<(), GpuError> {
        let max_binding = u64::from(self.caps.max_storage_binding_bytes);
        if bytes > max_binding {
            return Err(GpuError::BufferLimitExceeded {
                label,
                required_bytes: bytes,
                max_bytes: max_binding,
            });
        }
        if bytes > self.caps.max_buffer_bytes {
            return Err(GpuError::BufferLimitExceeded {
                label,
                required_bytes: bytes,
                max_bytes: self.caps.max_buffer_bytes,
            });
        }
        Ok(())
    }

    fn ensure_ca_buffers(&mut self, chunk_count: usize) -> Result<(), GpuError> {
        let needs_alloc = self
            .ca_buffers
            .as_ref()
            .is_none_or(|b| b.chunk_cap < chunk_count);
        if !needs_alloc {
            return Ok(());
        }

        let cap = chunk_count;
        let meta_bytes = checked_bytes::<CaChunkMeta>(cap, "ca_meta")?;
        let tiles_count = cap
            .checked_mul(CHUNK_TILES)
            .ok_or(GpuError::ChunkCountOverflow { count: cap })?;
        let base_bytes = checked_bytes::<CaBaseTile>(tiles_count, "ca_base")?;
        let state_bytes = checked_bytes::<CaTileState>(tiles_count, "ca_state")?;
        let peak_bytes = checked_bytes::<CaChunkPeak>(cap, "ca_peaks")?;

        self.check_storage_buffer_size("ca_meta", meta_bytes)?;
        self.check_storage_buffer_size("ca_base", base_bytes)?;
        self.check_storage_buffer_size("ca_in", state_bytes)?;
        self.check_storage_buffer_size("ca_out", state_bytes)?;
        self.check_storage_buffer_size("ca_peaks", peak_bytes)?;

        let params = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ca_params"),
            size: size_of::<CaUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let meta = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ca_meta"),
            size: meta_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let base = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ca_base"),
            size: base_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ca_in = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ca_in"),
            size: state_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ca_out = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ca_out"),
            size: state_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let peaks = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ca_peaks"),
            size: peak_bytes,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging_out = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ca_staging_out"),
            size: state_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let staging_peaks = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ca_staging_peaks"),
            size: peak_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ca_bind_group"),
            layout: &self.ca_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: meta.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: base.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: ca_in.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: ca_out.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: peaks.as_entire_binding(),
                },
            ],
        });

        self.ca_buffers = Some(CaBuffers {
            chunk_cap: cap,
            params,
            meta,
            base,
            ca_in,
            ca_out,
            peaks,
            staging_out,
            staging_peaks,
            bind_group,
        });
        Ok(())
    }

    fn ensure_agent_buffers(&mut self, agent_count: usize) -> Result<(), GpuError> {
        let needs_alloc = self
            .agent_buffers
            .as_ref()
            .is_none_or(|b| b.agent_cap < agent_count);
        if !needs_alloc {
            return Ok(());
        }

        let cap = agent_count;
        let agent_bytes = checked_bytes_agent::<GpuHotAgent>(cap)?;
        let wake_bytes = checked_bytes_agent::<u32>(cap)?;

        self.check_storage_buffer_size("agent_records", agent_bytes)?;
        self.check_storage_buffer_size("agent_wake_queue", wake_bytes)?;

        let params = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("agent_params"),
            size: size_of::<AgentUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let agents = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("agent_records"),
            size: agent_bytes,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let wake_queue = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("agent_wake_queue"),
            size: wake_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let wake_counter = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("agent_wake_counter"),
            size: size_of::<u32>() as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging_agents = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("agent_staging_records"),
            size: agent_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let staging_wakes = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("agent_staging_wakes"),
            size: wake_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let staging_counter = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("agent_staging_counter"),
            size: size_of::<u32>() as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("agent_bind_group"),
            layout: &self.agent_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: agents.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wake_queue.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wake_counter.as_entire_binding(),
                },
            ],
        });

        self.agent_buffers = Some(AgentBuffers {
            agent_cap: cap,
            params,
            agents,
            wake_queue,
            wake_counter,
            staging_agents,
            staging_wakes,
            staging_counter,
            bind_group,
        });
        Ok(())
    }

    fn read_buffer_bytes(
        &self,
        buffer: &wgpu::Buffer,
        size: u64,
        label: &'static str,
    ) -> Result<Vec<u8>, GpuError> {
        let slice = buffer.slice(..size);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| GpuError::DevicePollFailed(e.to_string()))?;

        match rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                return Err(GpuError::BufferMapFailed {
                    label,
                    reason: e.to_string(),
                });
            }
            Err(e) => {
                return Err(GpuError::BufferMapFailed {
                    label,
                    reason: e.to_string(),
                });
            }
        }

        let data = slice.get_mapped_range().to_vec();
        buffer.unmap();
        Ok(data)
    }

    /// Run CA hourly stencil and/or daily vegetation growth on the GPU for the provided active chunks.
    /// Performs no silent CPU fallback. Returns [`CaStepOutput`] containing day peaks when `params.is_day`.
    pub fn step_active_ca(
        &mut self,
        params: &CaStepParams,
        meta: &[CaChunkMeta],
        base_tiles: &[CaBaseTile],
        ca_in: &[CaTileState],
        ca_out: &mut [CaTileState],
    ) -> Result<CaStepOutput, GpuError> {
        params.validate()?;

        let chunk_count = meta.len();
        if chunk_count == 0 {
            return Err(GpuError::ChunkCountOverflow { count: 0 });
        }
        let chunk_count_u32 =
            u32::try_from(chunk_count).map_err(|_| GpuError::ChunkCountOverflow {
                count: chunk_count,
            })?;
        let expected_tiles = chunk_count
            .checked_mul(CHUNK_TILES)
            .ok_or(GpuError::ChunkCountOverflow { count: chunk_count })?;
        if base_tiles.len() != expected_tiles
            || ca_in.len() != expected_tiles
            || ca_out.len() != expected_tiles
        {
            return Err(GpuError::MismatchedCaSlices {
                chunks: chunk_count,
                base_tiles: base_tiles.len(),
                ca_in: ca_in.len(),
                ca_out: ca_out.len(),
            });
        }
        if chunk_count_u32 > self.caps.max_workgroups_per_dim {
            return Err(GpuError::WorkgroupLimitExceeded {
                label: "ca_step_main.z",
                requested: chunk_count_u32,
                max: self.caps.max_workgroups_per_dim,
            });
        }

        // Validate neighbor indices and finiteness of chunk metadata.
        for (i, m) in meta.iter().enumerate() {
            let chunk_slot = i as u32;
            if !m.crowd_seed.is_finite() {
                return Err(GpuError::NonFiniteInput {
                    field: "meta.crowd_seed",
                });
            }
            for nb in [m.nb_w, m.nb_e, m.nb_n, m.nb_s] {
                if nb != NO_NEIGHBOR_SLOT && nb >= chunk_count_u32 {
                    return Err(GpuError::InvalidNeighborSlot {
                        chunk_slot,
                        neighbor_slot: nb,
                        chunk_count: chunk_count_u32,
                    });
                }
            }
        }

        // Validate finiteness of base terrain and dynamic CA input tiles.
        for b in base_tiles {
            if !b.elev_m.is_finite()
                || !b.river_discharge.is_finite()
                || !b.temp_mean_c.is_finite()
                || !b.surface_moisture.is_finite()
                || !b.soil_npk.is_finite()
                || !b.rough_target.is_finite()
            {
                return Err(GpuError::NonFiniteInput { field: "base_tiles" });
            }
        }
        for t in ca_in {
            if !t.water_depth_m.is_finite()
                || !t.temperature_c.is_finite()
                || !t.flora_kcal.is_finite()
                || !t.pathogen_load.is_finite()
                || !t.detritus_mass.is_finite()
                || !t.moisture_delta.is_finite()
                || !t.surface_roughness.is_finite()
                || !t.compaction.is_finite()
                || !t.elev_delta_m.is_finite()
                || !t.roof_occlusion.is_finite()
            {
                return Err(GpuError::NonFiniteInput { field: "ca_in" });
            }
        }

        self.ensure_ca_buffers(chunk_count)?;
        let bufs = self
            .ca_buffers
            .as_ref()
            .ok_or(GpuError::InternalBufferUninitialized {
                label: "ca_buffers",
            })?;

        let uniform = CaUniform {
            chunk_count: chunk_count_u32,
            is_hour: u32::from(params.is_hour),
            is_day: u32::from(params.is_day),
            ablate_pathogens: u32::from(params.ablate_pathogens),
            seasonal_temp_offset_c: params.seasonal_temp_offset_c,
            _p0: 0,
            _p1: 0,
            _p2: 0,
        };
        let zero_peaks = vec![CaChunkPeak::default(); chunk_count];

        self.queue
            .write_buffer(&bufs.params, 0, bytemuck::bytes_of(&uniform));
        self.queue
            .write_buffer(&bufs.meta, 0, bytemuck::cast_slice(meta));
        self.queue
            .write_buffer(&bufs.base, 0, bytemuck::cast_slice(base_tiles));
        self.queue
            .write_buffer(&bufs.ca_in, 0, bytemuck::cast_slice(ca_in));
        self.queue
            .write_buffer(&bufs.peaks, 0, bytemuck::cast_slice(&zero_peaks));

        let out_bytes = checked_bytes::<CaTileState>(expected_tiles, "ca_out")?;
        let peak_bytes = checked_bytes::<CaChunkPeak>(chunk_count, "ca_peaks")?;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ca_step_encoder"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("ca_step_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.ca_pipeline);
            pass.set_bind_group(0, &bufs.bind_group, &[]);
            pass.dispatch_workgroups(2, 2, chunk_count_u32);
        }
        encoder.copy_buffer_to_buffer(&bufs.ca_out, 0, &bufs.staging_out, 0, out_bytes);
        encoder.copy_buffer_to_buffer(&bufs.peaks, 0, &bufs.staging_peaks, 0, peak_bytes);
        self.queue.submit(Some(encoder.finish()));

        let out_raw = self.read_buffer_bytes(&bufs.staging_out, out_bytes, "ca_staging_out")?;
        let peaks_raw =
            self.read_buffer_bytes(&bufs.staging_peaks, peak_bytes, "ca_staging_peaks")?;

        ca_out.copy_from_slice(bytemuck::cast_slice(&out_raw));
        let peaks: &[CaChunkPeak] = bytemuck::cast_slice(&peaks_raw);

        let mut output = CaStepOutput::default();
        if params.is_day {
            let mut best_temp = f32::NEG_INFINITY;
            let mut best_temp_pos = (0u16, 0u16);
            let mut best_path = f32::NEG_INFINITY;
            let mut best_path_pos = (0u16, 0u16);
            let mut any_temp = false;
            let mut any_path = false;

            for p in peaks {
                if let Some(temp) = p.decode_max_temp_c()
                    && (!any_temp || temp > best_temp)
                {
                    best_temp = temp;
                    best_temp_pos = (
                        (p.max_temp_pos & 0xFFFF) as u16,
                        ((p.max_temp_pos >> 16) & 0xFFFF) as u16,
                    );
                    any_temp = true;
                }
                if let Some(path) = decode_ord_f32(p.peak_path_bits)
                    && (!any_path || path > best_path)
                {
                    best_path = path;
                    best_path_pos = (
                        (p.peak_path_pos & 0xFFFF) as u16,
                        ((p.peak_path_pos >> 16) & 0xFFFF) as u16,
                    );
                    any_path = true;
                }
            }

            output.max_temp_c = if any_temp { best_temp } else { 0.0 };
            output.max_temp_pos = best_temp_pos;
            output.peak_pathogen = if any_path { best_path } else { 0.0 };
            output.peak_pathogen_pos = best_path_pos;
            output.has_day_peaks = true;
        }

        Ok(output)
    }

    /// Integrate reactive agent vitals, travel, and crisis/peer wake extraction on the GPU.
    /// Appends woken agent indices to `wake_out` (cleared on entry) and returns the wake count.
    pub fn step_agent_bodies(
        &mut self,
        params: &AgentStepParams,
        agents: &mut [GpuHotAgent],
        wake_out: &mut Vec<u32>,
    ) -> Result<usize, GpuError> {
        wake_out.clear();
        params.validate()?;

        let agent_count = agents.len();
        if agent_count == 0 {
            return Ok(0);
        }
        let agent_count_u32 =
            u32::try_from(agent_count).map_err(|_| GpuError::AgentCountOverflow {
                count: agent_count,
            })?;
        let groups_u32 = agent_count_u32.div_ceil(AGENT_WORKGROUP_SIZE as u32);
        if groups_u32 > self.caps.max_workgroups_per_dim {
            return Err(GpuError::WorkgroupLimitExceeded {
                label: "agent_body_main.x",
                requested: groups_u32,
                max: self.caps.max_workgroups_per_dim,
            });
        }

        for a in agents.iter() {
            if !a.all_fields_finite() {
                return Err(GpuError::NonFiniteInput { field: "agents" });
            }
        }

        self.ensure_agent_buffers(agent_count)?;
        let bufs = self
            .agent_buffers
            .as_ref()
            .ok_or(GpuError::InternalBufferUninitialized {
                label: "agent_buffers",
            })?;

        let uniform = AgentUniform {
            agent_count: agent_count_u32,
            tick_lo: params.tick_lo,
            width: params.width,
            height: params.height,
            dt_days: params.dt_days,
            max_stride_tiles: params.max_stride_tiles,
            seed_lo: params.seed_lo,
            wake_period: params.wake_period,
        };
        let zero_counter = 0u32;

        self.queue
            .write_buffer(&bufs.params, 0, bytemuck::bytes_of(&uniform));
        self.queue
            .write_buffer(&bufs.agents, 0, bytemuck::cast_slice(agents));
        self.queue
            .write_buffer(&bufs.wake_counter, 0, bytemuck::bytes_of(&zero_counter));

        let agent_bytes = checked_bytes_agent::<GpuHotAgent>(agent_count)?;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("agent_body_encoder"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("agent_body_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.agent_pipeline);
            pass.set_bind_group(0, &bufs.bind_group, &[]);
            pass.dispatch_workgroups(groups_u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&bufs.agents, 0, &bufs.staging_agents, 0, agent_bytes);
        encoder.copy_buffer_to_buffer(
            &bufs.wake_counter,
            0,
            &bufs.staging_counter,
            0,
            size_of::<u32>() as u64,
        );
        self.queue.submit(Some(encoder.finish()));

        let agents_raw =
            self.read_buffer_bytes(&bufs.staging_agents, agent_bytes, "agent_staging_records")?;
        let counter_raw = self.read_buffer_bytes(
            &bufs.staging_counter,
            size_of::<u32>() as u64,
            "agent_staging_counter",
        )?;

        agents.copy_from_slice(bytemuck::cast_slice(&agents_raw));
        let raw_wake_count = *bytemuck::from_bytes::<u32>(&counter_raw);
        let wake_count = (raw_wake_count as usize).min(agent_count);

        if wake_count > 0 {
            let wake_bytes = checked_bytes_agent::<u32>(wake_count)?;
            let mut wake_encoder =
                self.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("agent_wake_readback_encoder"),
                    });
            wake_encoder.copy_buffer_to_buffer(
                &bufs.wake_queue,
                0,
                &bufs.staging_wakes,
                0,
                wake_bytes,
            );
            self.queue.submit(Some(wake_encoder.finish()));

            let wakes_raw =
                self.read_buffer_bytes(&bufs.staging_wakes, wake_bytes, "agent_staging_wakes")?;
            wake_out.extend_from_slice(bytemuck::cast_slice(&wakes_raw));
        }

        Ok(wake_out.len())
    }
}

// ---------------------------------------------------------------------------
// Helpers for checked byte sizing & pipeline creation
// ---------------------------------------------------------------------------

fn checked_bytes<T>(count: usize, _label: &'static str) -> Result<u64, GpuError> {
    (count as u64)
        .checked_mul(size_of::<T>() as u64)
        .ok_or(GpuError::ChunkCountOverflow { count })
}

fn checked_bytes_agent<T>(count: usize) -> Result<u64, GpuError> {
    (count as u64)
        .checked_mul(size_of::<T>() as u64)
        .ok_or(GpuError::AgentCountOverflow { count })
}

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn create_ca_pipeline(
    device: &wgpu::Device,
) -> Result<(wgpu::BindGroupLayout, wgpu::ComputePipeline), GpuError> {
    let error_scope = ErrorScopeGuard::push(device, wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ca_step.wgsl"),
        source: wgpu::ShaderSource::Wgsl(CA_WGSL.into()),
    });
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ca_bgl"),
        entries: &[
            uniform_entry(0),
            storage_entry(1, true),
            storage_entry(2, true),
            storage_entry(3, true),
            storage_entry(4, false),
            storage_entry(5, false),
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ca_pipeline_layout"),
        bind_group_layouts: &[&bgl],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("ca_step_pipeline"),
        layout: Some(&pl),
        module: &shader,
        entry_point: Some("ca_step_main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    if let Some(err) = error_scope.pop() {
        return Err(GpuError::ShaderValidationFailed(err.to_string()));
    }
    Ok((bgl, pipeline))
}

fn create_agent_pipeline(
    device: &wgpu::Device,
) -> Result<(wgpu::BindGroupLayout, wgpu::ComputePipeline), GpuError> {
    let error_scope = ErrorScopeGuard::push(device, wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("agent_body.wgsl"),
        source: wgpu::ShaderSource::Wgsl(AGENT_WGSL.into()),
    });
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("agent_bgl"),
        entries: &[
            uniform_entry(0),
            storage_entry(1, false),
            storage_entry(2, false),
            storage_entry(3, false),
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("agent_pipeline_layout"),
        bind_group_layouts: &[&bgl],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("agent_body_pipeline"),
        layout: Some(&pl),
        module: &shader,
        entry_point: Some("agent_body_main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    if let Some(err) = error_scope.pop() {
        return Err(GpuError::ShaderValidationFailed(err.to_string()));
    }
    Ok((bgl, pipeline))
}
