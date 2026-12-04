# unosim: Open-Source Emergent World Simulator — Master Architecture & Roadmap (V5)

## 1. Vision & Six Guiding Mottos

Version 5 builds strictly from physicalist first principles (`40 B` sparse periodic-element stoichiometry across 24 elements, continuous geometry, `StructuralAssembly` passive SI solvers, Rayon-parallel 2.5D CA with ghost-halo cross-chunk physics & pathogens, and `EvoMind` Typed Hierarchical Options + Compression Progress + Empowerment + Recursive `GrammarExpr` + non-telepathic external-trace imitation) inside **16 GB of local RAM** with zero cloud APIs or LLMs. All verified scientific citations, DOIs, and ISBNs live in [references.bib](references.bib).

Every architectural choice adheres to six strict mottos:

1. **Local Only, No LLMs:** Runs deterministically on a single 16 GB workstation or server with zero cloud APIs, zero network dependencies, pure-Rust software `libm` transcendentals, and zero neural language models in either the simulation loop or the translation layer.
2. **Hard Code Only the Physical Universe (+ Agnostic Biological/Cognitive Hardware):** Hardcode physics, geomorphology, ecology, biology, and neutral perceptual/cognitive hardware. Never hardcode social constructs—zero engine structs for `Institution`, `Contract`, `Law`, `Currency`, `Border`, `Kinship`, or `TechDAG`, and zero telepathic mind/vital/genome reads.
3. **Dream Big, See Small:** Combine continental migrations, cross-basin SEIR epidemics, cultural/dialect divergence, and multi-node physical engineering across distinct geological provinces with uninterrupted individual agency down to a single organism's physiology, episodic memory, and shaped physical matter.
4. **Research = Per-Mechanic Soundness & Built-In Ablations:** Ground every biological, ecological, and cognitive mechanism in empirical science (tracked in `references.bib`), validate physical conservation, passivity, finiteness, and forced-Rayon determinism via automated soundness suites, and gate every major subsystem behind explicit orthogonal runtime ablation flags (`--ablate-*`).
5. **Expect Different:** It will not turn out like we expect at all, and that is *good*—divergence from Earth or Western historical templates is positive proof the simulation is unrigged and discovering its own attractors. Zero parity quotas or milestone gates.
6. **As Feasibly Devoid of Western and Anthropocentric Bias as Possible:** Eliminate unexamined Western historical/economic assumptions (nuclear families, *homo economicus*, private property, Eurasian tech ladders, prestige-by-wealth) and anthropocentric defaults (mandatory vocal speech, mandatory human sociality/pair-bonding, fixed 37°C endothermy, obligate binary reproduction, fixed human gestation/maturity/metabolism, terrestrial bipedalism, European temperate climate) via evolvable biological and planetary parameterization.

---

## 2. Deployment Profiles & Local Resource Budget (`<= 16 GB` RAM)

Both deployment profiles execute the identical deterministic Rust kernel (`unosim-core`, `unosim-ca`, `unosim-worldgen`, `unosim-mind`, `unosim-sim`, `unosim-cli`) with zero `HashMap`/`HashSet`/`RandomState`, counter-based ChaCha8 `DetRng`, and pure-Rust `libm` transcendentals.

| Dimension | Profile A: Research & Ablation Engine | Profile B: Persistent World |
| --- | --- | --- |
| **Contiguous World Scale** | `128x128`–`512x512` sparse CA grid, 120–2,000 organisms | `1024x1024` sparse CA grid, 500–15,000 organisms |
| **Tick Granularity** | **10 sim-minutes (`144` ticks/day, `52,560` ticks/year)** with exact target-tick `TimingWheel` | Identical canonical tick & physics resolution |
| **Compute Backend** | **100% deterministic CPU** (4-color checkerboard Rayon + canonical `GlobalSync`) | Identical deterministic CPU kernel |
| **RAM Footprint** | `HotAgentState <= 192 B` + single-allocation `Box<ColdAgentMind>` (~55 KB/organism) -> ~100–650 MiB | **~1.0–1.5 GiB active** at 15,000 organisms on `1024x1024` (well within 16 GB budget) |
| **Chronicle & Snapshots** | Atomic versioned Zstd snapshots + optional `--no-chronicle-db` bounded SQLite spill | Same atomic checkpointing + bounded provenance spill |

### Optional Neutral Extension: The Physical Beacon (`--ablate-beacon`)

Controlled A/B comparisons of an external physical perturbation run on identical RNG seeds:
* **Uncontacted Control (`--ablate-beacon`):** Pure closed world with zero external physical artifact.
* **Beacon Active (default off via `--ablate-beacon`):** Places one indestructible neutral crystalline artifact at the map center emitting a periodic physical EM wave pulse and weathered surface motif—zero English text, zero currency, zero scripted reactions. Any behavioral, symbolic, or spatial response emerges strictly from unmodified `EvoMind` cognition.

---

## 3. Continental Geomorphology, 2.5D Sparse CA & Multi-Scale Physics

### 3.1 Four-Stage Geomorphology & 24-Element Crustal Genesis (`unosim-worldgen`)
1. **Tectonic Uplift & Lithology:** Multi-basin Voronoi ridge sutures, fault arcs, and continuous lithology fields (`Granite`, `Basalt`, `Metamorphic`, `Limestone`, `Sandstone`, `Shale`) with zero modulo-basin hardcoding.
2. **Priority-Flood & Stream Power Incision:** Exact Barnes et al. (2014) Priority-Flood depression filling and Whipple & Tucker (1999) Stream Power Law incision + hillslope/debris diffusion. Pass-sealing (`--ablate-passes`) runs **before** final drainage filling so sealed maps stay strictly zero-interior-sink.
3. **Parameterized Planetary Climate (`ClimateConfig`):** Configurable `warm_edge_temp_c`, `lat_temp_span_c`, `wind_from_east` prevailing moisture advection (orographic rain shadows), and `axial_tilt_deg` seasonal temperature/fertility cycles spanning climate-neutral ecozones (`PelagicOcean`, `WetlandBasin`, `MesicGrassland`, `DenseCanopy`, `AridBarrens`, `BorealTaiga`, `Montane`, `AlpineTundra`).
4. **24-Element Causal Crustal Strata:** 24 mass-conserving `StratumMineral` types covering every periodic element in `ELEMENT_TABLE` (`H, C, N, O, Na, Mg, Al, Si, P, S, Cl, K, Ca, Ti, Fe, Co, Ni, Cu, Zn, Ag, Sn, Pb, Au, Li`), exposed strictly layer-by-layer via physical `excavate_tile`.

### 3.2 Sparse 2.5D CA, Ghost-Halo Seams & O(1) HPA* (`unosim-ca`)
* **`DirtySparseGrid` (`32x32` chunks):** Pre-pass ghost-halo border snapshots guarantee zero uphill cross-chunk water pumping, seamless cross-chunk excavated canals, exact pairwise heat conservation across seams, cross-chunk pathogen water advection, decaying chemosensory `scent_bits`/`scent_intensity` plumes, compaction/roughness trail wear, weathered `PhysicalMark`s, and automatic heap reclamation of dormant equilibrium chunks.
* **`PortalGraph` (HPA*):** O(1) 4-direction per-chunk adjacency (`adj: Vec<[u16; 4]>`) plus 16-bit intra-chunk BFS border-to-border reachability (`internal_conn`), bidirectional neighbor invalidation on `flush_dirty`, and morphology-parameterized `PassabilitySpec`.

### 3.3 Exact `40 B` Chemistry, Mode-Free Kinematics & Multi-Node `StructuralAssembly`
* **`MatterComp` (`40 B` exact):** Continuous `derive_props` (smooth regular-solution alloy curve, Wiedemann-Franz thermal conductivity, oxidation resistivity), symmetric Ellingham/electrolytic redox (`react_matter_pair` with exact SI endothermic enthalpy, aerobic sulfide roasting, shared ambient O₂ budget), and anaerobic fermentation vs. aerobic putrefaction (`step_biochemistry`).
* **`PhysicalGeometry` & `apply_kinematic_force`:** Zero machining modes or tool enums—deforms edges, cavities, sheets, and cordage purely from Hertzian stress, relative hardness, ductility, contact area, and tangential ratio, strictly conserving detached brittle fracture chips and generating localized flash/spark temperatures on high-stress strikes.
* **`StructuralAssembly` (`<= 64` nodes, 6 physical `JointKind`s):** Multi-node creation, attachment, cavity filling, disassembly (`Unbind`), and 2D vehicle riding (`Mount`/`Dismount`) strictly within local reach (`<= 8.5 m`). Level-2 solvers use unconditionally stable analytical exponential integration for thermal cooling and EM rotor braking (`dt = 10 s` passive), Carnot + First-Law bounded steam torque, BFS-verified conductive circuits with finite anode oxidation depletion, Hookean `FlexibleTether` snapping, true solid-vs-hollow Archimedes buoyancy (rocks sink, hollow hulls float), and barometric aerodynamic lift.

---

## 4. Agnostic Biological Hardware & Non-Telepathic `EvoMind` (`unosim-mind`, `unosim-sim`)

* **Evolvable `Genome64` (Uniform 2-Byte Decoding):** Eliminates Irwin-Hall variance collapse and anthropocentric constants via Kleiber allometry (`body_mass_kg` → $70 M^{0.75}$ basal burn), ectotherm↔endotherm `thermoregulation_homeothermy`, `thermal_pref_c` (`8..38°C`), 4 `ReproMode`s (`AsexualFission`, `Hermaphrodite`, `MultiMatingType`, `BinarySexual`), evolvable `gestation_days`, `maturity_years`, `clutch_size`, `fertility_seasonality`, `offspring_investment`, `senescence_onset_years`, `affiliation_polarity` (`-1.0` solitary/territorial with crowding stress → `+1.0` contact-seeking), `collective_valence_weight`, `locomotion_mode` (`Terrestrial`, `Amphibious`, `Climbing`), `preferred_signal_channel`, and 5 `ImitationBias` strategies (`SoloExplorer`, `Conformist`, `SuccessBiased`, `AntiConformist`, `SimilarityGated`).
* **Non-Telepathic `EvoMind`:**
  * **16 Pure Physical `MotorPrim`s** orchestrated by unified value scoring over active multi-step `TypedOption`s (`active_option` + `option_cursor`, cleanly separated from `sleep_ticks`), `ForwardTransition` value prediction (`O(1)` K=8 tournament ACT-R eviction), Schmidhuber Compression Progress, exact Klyubin channel-capacity Empowerment (`ln(k.max(1))` lookup table), `Episode` spatial recall (`O(1)` K=8 tournament ACT-R eviction), bounded acyclic `GrammarExpr` (`slot 0` reserved `Empty`, `eval_expr_pred`), and species-agnostic `TomModel` + Turner et al. (1987) Meta-Contrast Ratio.
  * **Zero Telepathy:** Physical interactions require `d <= 1` tile; deliberation reads strictly `ObservableSurface` posture/carried cues, tile scents, weathered `PhysicalMark`s, and `SignalPacket`s (zero `expr_hint` mind copying, zero reading peer `energy_kcal`/`genome` during deliberation, listener-only dialect drift + generational articulatory drift, and purely external 4-step `ObservedMotorTrace` imitation).
* **Cross-Basin SEIR Epidemiology:** Environmental shedding, proximity contagion (`d <= 2`), carcass detritus/pathogen deposition, downstream water advection, and dynamic acquired `immune_response`.

---

## 5. Automated Per-Mechanic Soundness & All 10 Orthogonal Ablations (`soundness.rs`)

`unosim-cli soundness` executes non-tautological verification (hashing world state **excluding** `config.ablations`, forcing real Rayon execution even on `128x128`, and stepping Zstd-reloaded checkpoints forward by 200 ticks):

| Flag | Subsystem Gated | Soundness Verification |
| --- | --- | --- |
| `--ablate-empowerment` | Klyubin channel-capacity Empowerment | Non-tautological state divergence |
| `--ablate-curiosity` | Schmidhuber Compression Progress | Orthogonal to empowerment; state divergence |
| `--ablate-grammar` | Recursive `GrammarExpr` & `eval_expr_pred` | `grammar_nodes_total == 0` + state divergence |
| `--ablate-signals` | Non-telepathic `SignalPacket` & `Lexicon` decoding | `signal_exchanges == 0` + state divergence |
| `--ablate-imitation` | Multi-step external-trace imitation | `distinct_options_active` delta + state divergence |
| `--ablate-tom` | Interaction-driven `TomModel` valence/fear/attachment | Zeroed ToM metrics + state divergence |
| `--ablate-affiliation` | Affiliation stress & social contact calming | `social_contacts == 0` + state divergence |
| `--ablate-pathogens` | Pathogen seeding, shedding, contagion & water advection | `peak_pathogen_load == 0.0` + state divergence |
| `--ablate-passes` | Geomorphological inter-valley saddle passes | Zero-sink hydrology + migration count & state divergence |
| `--ablate-beacon` | Neutral central physical EM/mark artifact | `em_pulses_emitted` delta + state divergence |

---

## 6. Roadmap

- **Milestone 1 (Complete):** Continuum 24-element chemistry, mode-free kinematic geometry, passive SI multi-node `StructuralAssembly`, ghost-halo sparse 2.5D CA, O(1) HPA*, and 4-stage sink-free worldgen.
- **Milestone 2 (Complete):** `EvoMind`, pure physical `WorldSim`, non-telepathic signaling/imitation, de-biased `Genome64` life-history, verified [references.bib](references.bib), and 13-check non-tautological `soundness.rs` suite.
- **Milestone 3 (Complete):** Multi-auditor convergence (all 6 mottos + holistic engineering audit) and long-horizon unablated `256x256` / `1024x1024` attractor observation sweeps.
- **Milestone 4 (Complete):** Strictly local, zero-LLM symbolic observation & procedural visualization layer (`unosim-translate`): single-file SQLite world archives (`unosim-cli sweep --archive`), legacy `.zst` folder support, and a Rust server-rendered (`axum` + `maud`) 5-tab localhost explorer (`unosim-cli view`) with overlapping non-Westphalian community layers, 3-tier grounded chronicle, agent/cultural network graphs, procedural artifact/glyph SVGs, and counterfactual ablation comparison lab.
