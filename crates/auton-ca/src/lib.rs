//! Clean-slate implementation of `auton-ca`.
//!
//! Provides six deterministic, zero-`unsafe`, zero-global-state modules modeling
//! elemental chemistry, continuous contact geometry, ecology, multi-node SI
//! structural assemblies, sparse 2.5D cellular automata terrain/physics, and
//! 2-level HPA* chunk routing.

pub mod element;
pub mod geometry;
pub mod ecology;
pub mod assembly;
pub mod grid;
pub mod hpa;

pub use assembly::{
    AssemblyEnv, AssemblyError, AssemblyJoint, AssemblyMarker, AssemblyNode, AssemblyStepReport,
    AssemblyTopologyCache, EmWavePulse, JointKind, StructuralAssembly,
};
pub use auton_core::AssemblyId;
pub use ecology::{FaunaCohort, pathogen_exposure_risk};
pub use element::{
    BiochemOutcome, BondPhase, DerivedMatterProps, ELEMENT_COUNT, ELEMENT_TABLE, Element,
    ElementError, ElementProps, MatterComp, ReactionOutcome, react_matter_pair, step_biochemistry,
    stratum_hardness,
};
pub use geometry::{
    KinematicDeformOutcome, PhysicalGeometry, PhysicalMark, apply_kinematic_force,
};
pub use grid::{
    ActiveChunk, BaseTileStrata, CHUNK_DIM, CHUNK_TILES, ChunkCoord, ChunkWaterFlux,
    ColdTilePlanes, DirtySparseGrid, DynamicTileState, GridError, HotTilePlanes, MAX_CHUNK_MARKS,
    StaticBaseGrid, StaticChunk, StepPhysicsPeaks, TilePos, base_biome_roughness,
};
pub use hpa::{AStarScratch, PassabilitySpec, PortalError, PortalGraph};
