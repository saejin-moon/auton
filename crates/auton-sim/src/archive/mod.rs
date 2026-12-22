//! Sharded Zstd-dictionary SQLite world archive (`v2` clean-slate only).

mod codec;
mod store;

pub(crate) use codec::{
    IframeStateInner, decode_keyframe_zst_inner, encode_keyframe_zst_inner,
    encode_sharded_year_inner,
};
pub(crate) use store::{AsyncArchiveWriterInner, WorldArchiveInner};

use crate::world::WorldSimInner;
use crate::{ARCHIVE_SCHEMA_VERSION, ArchiveClimateMeta, ArchiveMeta};

pub trait ArchiveMetaExt {
    fn from_sim_inner(sim: &WorldSimInner, initial_agents: usize) -> ArchiveMeta;
}

impl ArchiveMetaExt for ArchiveMeta {
    fn from_sim_inner(sim: &WorldSimInner, initial_agents: usize) -> ArchiveMeta {
        ArchiveMeta {
            schema_version: ARCHIVE_SCHEMA_VERSION,
            world_seed: sim.config.world_seed,
            grid_width: sim.config.grid_width,
            grid_height: sim.config.grid_height,
            tile_meters: sim.config.scale.tile_meters,
            profile: sim.config.profile,
            initial_agents,
            climate: ArchiveClimateMeta {
                warm_edge_temp_c: 29.0,
                lat_temp_span_c: 22.0,
                wind_from_east: false,
                axial_tilt_deg: 23.4,
            },
            ablations: sim.config.ablations,
        }
    }
}
