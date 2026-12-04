//! V5 2.5D dirty-chunk sparse CA grid (Rayon-parallel), HPA* chunk-portal pathfinding,
//! exact 40-byte sparse periodic-element stoichiometry, continuous geometry,
//! sparse `StructuralAssembly` + passive SI-unit solvers, and ecological cohorts.

pub mod assembly;
pub mod ecology;
pub mod element;
pub mod geometry;
pub mod grid;
pub mod hpa;

pub use assembly::{
    AssemblyEnv, AssemblyId, AssemblyJoint, AssemblyMarker, AssemblyNode, AssemblyStepReport,
    AssemblyTopologyCache, EmWavePulse, JointKind, StructuralAssembly,
};
pub use ecology::{FaunaCohort, pathogen_exposure_risk};
pub use element::{
    BiochemOutcome, BondPhase, DerivedMatterProps, ELEMENT_COUNT, ELEMENT_TABLE, Element,
    ElementProps, MatterComp, ReactionOutcome, react_matter_pair, step_biochemistry,
};
pub use geometry::{
    KinematicDeformOutcome, PhysicalGeometry, PhysicalMark, apply_kinematic_force,
};
pub use grid::{
    ActiveChunk, BaseTileStrata, CHUNK_DIM, CHUNK_TILES, ChunkCoord, ChunkWaterFlux,
    DirtySparseGrid, DynamicTileState, MAX_CHUNK_MARKS, TilePos,
};
pub use hpa::{AStarScratch, PassabilitySpec, PortalGraph};
