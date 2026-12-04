//! Compile-time type-checked server-rendered Rust HTML views (`maud`) for all 5 tabs
//! and all 4 inspector partials (zero raw `.html` files, zero external CDNs).

use crate::cluster::{CommunityCluster, CommunityLayer};
use crate::compare::{ComparePayload, format_repro_command};
use crate::graphs::{AgentNetworkPayload, CultureNetworkPayload, EvolutionPoint};
use crate::index::RunIndex;
use crate::svg::{render_assembly_svg, render_glyph_svg};
use crate::translate::{
    ChronicleEntry, TranslatedBlock, TranslationMode, translate_agent, translate_assembly,
    translate_community, translate_grammar_expr, translate_option, translate_tile,
};
use maud::{DOCTYPE, Markup, PreEscaped, html};
use std::fmt::Write;
use unosim_ca::{BaseTileStrata, DynamicTileState, MatterComp, PhysicalGeometry, StructuralAssembly};
use unosim_mind::{ColdAgentMind, HotAgentState};

fn render_block(block: &TranslatedBlock, mode: TranslationMode) -> Markup {
    html! {
        @match mode {
            TranslationMode::Narrative => {
                p class="narrative-text" { (block.narrative) }
                details {
                    summary { "Inspect Evidence" }
                    p style="font-size:12px;color:#94a3b8;margin:4px 0" { (block.field_journal) }
                    div class="raw-box" { (block.raw_evidence) }
                }
            }
            TranslationMode::FieldJournal => {
                p class="narrative-text" { (block.field_journal) }
                details {
                    summary { "Raw Evidence" }
                    div class="raw-box" { (block.raw_evidence) }
                }
            }
            TranslationMode::Raw => {
                div class="raw-box" { (block.raw_evidence) }
            }
        }
    }
}

pub fn page_shell(
    active_tab: &str,
    index: &RunIndex,
    year: u32,
    mode: TranslationMode,
    has_compare: bool,
    content: Markup,
) -> Markup {
    let years_csv = index
        .years
        .iter()
        .map(|y| y.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let yr_idx = index.years.iter().position(|&y| y == year).unwrap_or(0);
    let max_idx = index.years.len().saturating_sub(1);
    let mkey = mode.key();
    let tabs = [
        ("map", "Map", "/"),
        ("chronicle", "Chronicle", "/chronicle"),
        ("network", "Network & Evolution", "/network"),
        ("culture", "Culture & Mind", "/culture"),
        ("lab", "Lab / Compare", "/lab"),
    ];
    let tab_href = |base: &str| format!("{base}?year={year}&mode={mkey}");
    let mode_href = |mk: &str| {
        let base = match active_tab {
            "chronicle" => "/chronicle",
            "network" => "/network",
            "culture" => "/culture",
            "lab" => "/lab",
            _ => "/",
        };
        format!("{base}?year={year}&mode={mk}")
    };

    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { "unosim-translate · " (active_tab) " · Y" (format!("{year:03}")) }
                link rel="stylesheet" href="/assets/style.css";
            }
            body data-year=(year) data-years=(years_csv) data-mode=(mkey) data-world-w=(index.meta.grid_width) data-world-h=(index.meta.grid_height) {
                header class="topbar" {
                    div class="brand" {
                        span { "unosim-translate" }
                        span class="tag" { (index.meta.grid_width) "×" (index.meta.grid_height) " · seed " (index.meta.world_seed) }
                        @if has_compare {
                            span class="pill ok" { "Compare Loaded" }
                        }
                    }
                    nav class="nav-tabs" {
                        @for (k, lbl, base) in tabs {
                            a href=(tab_href(base)) class=(if active_tab == k { "active" } else { "" }) { (lbl) }
                        }
                    }
                }
                div class="controls-bar" {
                    div class="scrubber" {
                        button id="btn-first" class="btn" type="button" { "|<" }
                        button id="btn-prev" class="btn" type="button" { "<" }
                        input id="year-slider" type="range" min="0" max=(max_idx) value=(yr_idx);
                        span id="year-label" style="font-family:var(--font-mono);min-width:46px" {
                            "Y" (format!("{year:03}"))
                        }
                        button id="btn-next" class="btn" type="button" { ">" }
                        button id="btn-play" class="btn" type="button" { "Play" }
                    }
                    div class="mode-switch" {
                        span style="font-size:12px;color:var(--muted);margin-right:4px" { "Translation:" }
                        a href=(mode_href("narrative")) class=(if mode == TranslationMode::Narrative { "active" } else { "" }) { "Narrative" }
                        a href=(mode_href("field")) class=(if mode == TranslationMode::FieldJournal { "active" } else { "" }) { "Field Journal" }
                        a href=(mode_href("raw")) class=(if mode == TranslationMode::Raw { "active" } else { "" }) { "Raw" }
                    }
                }
                main { (content) }
                script src="/assets/app.js" {}
            }
        }
    }
}

pub fn map_tab(index: &RunIndex, year: u32, mode: TranslationMode, has_compare: bool) -> Markup {
    let summary = index.summaries.get(&year);
    let clusters = index.communities.get(&year).map(|v| v.as_slice()).unwrap_or(&[]);
    let content = html! {
        div class="map-layout" {
            aside class="sidebar" {
                h3 { "Geo Base" }
                label class="layer-opt" { input type="radio" name="geo-base" value="terrain" checked; "Topography & Rivers" }
                label class="layer-opt" { input type="radio" name="geo-base" value="biomes"; "Climate Ecozones" }
                label class="layer-opt" { input type="radio" name="geo-base" value="flora"; "Flora Biomass" }
                label class="layer-opt" { input type="radio" name="geo-base" value="temperature"; "Temperature & Fires" }

                h3 { "Communal (Overlapping)" }
                label class="layer-opt" {
                    input type="checkbox" data-comm="social" checked;
                    span class="swatch" style="background:#38bdf8" {}
                    "Social Bonds"
                }
                label class="layer-opt" {
                    input type="checkbox" data-comm="dialect" checked;
                    span class="swatch" style="background:#f59e0b" {}
                    "Dialect / Cultural"
                }
                label class="layer-opt" {
                    input type="checkbox" data-comm="spatial";
                    span class="swatch" style="background:#a78bfa" {}
                    "Spatial Co-Habitation"
                }

                h3 { "Field Heatmaps" }
                label class="layer-opt" { input type="checkbox" data-heatmap="scent" checked; "Scent Plumes" }
                label class="layer-opt" { input type="checkbox" data-heatmap="pathogens"; "Pathogen Load" }
                label class="layer-opt" { input type="checkbox" data-heatmap="structures" checked; "Walls / Roofs / Digs" }
                label class="layer-opt" { input type="checkbox" data-heatmap="compaction"; "Compacted Trails" }
                label class="layer-opt" { input type="checkbox" data-heatmap="marks"; "Weathered Marks" }
                label class="layer-opt" { input type="checkbox" data-heatmap="em_pulses"; "EM Pulses" }

                h3 { "Markers" }
                label class="layer-opt" { input type="checkbox" data-marker="agents" checked; "Organisms" }
                label class="layer-opt" { input type="checkbox" data-marker="assemblies" checked; "Physical Assemblies" }

                h3 { "Year " (year) " Snapshot" }
                @if let Some(s) = summary {
                    p style="font-size:12px;color:var(--muted)" {
                        "Alive: " strong style="color:var(--text)" { (s.population) } br;
                        "Assemblies: " (s.live_assemblies) " (maxN " (s.max_assembly_nodes) ")" br;
                        "Max T: " (format!("{:.1}°C", s.max_temp_c)) br;
                        "Clusters: " (clusters.len())
                    }
                }
            }
            section class="canvas-wrap" {
                canvas id="map-canvas" {}
                div class="map-zoom-btns" {
                    button id="btn-zoom-in" class="btn" type="button" { "+" }
                    button id="btn-zoom-out" class="btn" type="button" { "−" }
                    button id="btn-zoom-reset" class="btn" type="button" { "Reset" }
                }
                div id="map-hud" class="map-hud" { "Hover or click any tile, organism, cluster, or assembly…" }
            }
            aside id="inspector-drawer" class="inspector" {
                h3 { "Inspector" }
                p style="color:var(--muted);font-size:13px" {
                    "Click any tile, organism, overlapping communal cluster, or physical assembly on the map to inspect its biology, thoughts, signals, procedural geometry, and cross-year path."
                }
                @if !clusters.is_empty() {
                    h3 { "Active Clusters (Y" (format!("{year:03}")) ")" }
                    @for c in clusters.iter().take(12) {
                        div style="margin-bottom:6px" {
                            a href=(format!("/partial/community/{}?year={}&mode={}", c.id, year, mode.key())) data-partial="1" class=(format!("pill {}", c.layer.key())) {
                                (c.id) " (" (c.members.len()) ")"
                            }
                        }
                    }
                }
            }
        }
    };
    page_shell("map", index, year, mode, has_compare, content)
}

pub fn chronicle_tab(
    index: &RunIndex,
    year: u32,
    mode: TranslationMode,
    has_compare: bool,
    entries: &[ChronicleEntry],
    category_filter: Option<&str>,
    entity_filter: Option<&str>,
) -> Markup {
    let cats = ["Demographic", "Ecological/Epidemic", "Thermal/Material", "Communal", "Evolution"];
    let filtered: Vec<&ChronicleEntry> = entries
        .iter()
        .filter(|e| category_filter.map(|f| f.is_empty() || e.category == f).unwrap_or(true))
        .filter(|e| {
            entity_filter
                .map(|ef| ef.is_empty() || e.entity_ref.as_deref() == Some(ef))
                .unwrap_or(true)
        })
        .collect();
    let content = html! {
        div class="page-wrap" {
            div class="card" {
                h3 { "World Chronicle · " (filtered.len()) " Events" }
                div class="filter-row" {
                    a href=(format!("/chronicle?year={year}&mode={}", mode.key())) class=(if category_filter.unwrap_or("").is_empty() && entity_filter.unwrap_or("").is_empty() { "pill ok" } else { "pill" }) { "All" }
                    @for cat in cats {
                        a href=(format!("/chronicle?year={year}&mode={}&category={cat}", mode.key()))
                          class=(if category_filter == Some(cat) { "pill ok" } else { "pill" }) { (cat) }
                    }
                    @if let Some(ef) = entity_filter.filter(|s| !s.is_empty()) {
                        span class="pill ok" { "Entity: " (ef) }
                        a href=(format!("/chronicle?year={year}&mode={}", mode.key())) class="pill" { "Clear Entity" }
                    }
                    @if !index.has_localized_peaks {
                        span class="pill warn" { "Legacy .zst mode: intra-year peaks are unlocalized world-wide records" }
                    }
                }
            }
            @for e in filtered.iter().rev() {
                div class="card" {
                    div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap" {
                        div {
                            span class="pill" { "Y" (format!("{:03}", e.year)) }
                            span class="pill" { (e.category) }
                            @if let Some((x, y)) = e.location {
                                a class="pill ok" href=(format!("/?year={}&mode={}&focus_x={x}&focus_y={y}", e.year, mode.key())) {
                                    "Jump to (" (x) ", " (y) ")"
                                }
                            }
                            @if let Some(ref er) = e.entity_ref {
                                a class="pill ok" href=(format!("/?year={}&mode={}&inspect_community={er}", e.year, mode.key())) {
                                    "Inspect " (er)
                                }
                                a class="pill" href=(format!("/chronicle?year={year}&mode={}&entity={er}", mode.key())) {
                                    "Filter " (er)
                                }
                            }
                        }
                    }
                    (render_block(&e.text, mode))
                }
            }
        }
    };
    page_shell("chronicle", index, year, mode, has_compare, content)
}

fn render_svg_line_chart(title: &str, pts: &[(u32, f32)], color: &str, y_min: f32, y_max: f32) -> String {
    let w = 420.0_f32;
    let h = 135.0_f32;
    let pad = 24.0_f32;
    let span = (y_max - y_min).max(1e-4);
    let mut s = String::with_capacity(512);
    let _ = write!(s, "<svg viewBox=\"0 0 420 135\" class=\"chart-svg\">");
    let _ = write!(
        s,
        "<text x=\"10\" y=\"16\" fill=\"#94a3b8\" font-size=\"11\" font-family=\"ui-monospace,monospace\">{title}</text>"
    );
    if pts.len() >= 2 {
        let mut poly = String::new();
        for (i, &(_, v)) in pts.iter().enumerate() {
            let x = pad + (i as f32 / (pts.len() - 1) as f32) * (w - 2.0 * pad);
            let y = (h - pad) - ((v - y_min) / span).clamp(0.0, 1.0) * (h - 2.0 * pad - 10.0);
            let _ = write!(poly, "{x:.1},{y:.1} ");
        }
        let _ = write!(s, "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" points=\"{poly}\"/>");
    }
    if let Some(&(yr, v)) = pts.last() {
        let _ = write!(
            s,
            "<text x=\"310\" y=\"16\" fill=\"{color}\" font-size=\"11\" font-family=\"ui-monospace,monospace\">Y{yr:03}: {v:.2}</text>"
        );
    }
    s.push_str("</svg>");
    s
}

fn render_svg_dual_chart(title: &str, pts_a: &[(u32, f32)], pts_b: &[(u32, f32)], y_min: f32, y_max: f32) -> String {
    let w = 420.0_f32;
    let h = 140.0_f32;
    let pad = 24.0_f32;
    let span = (y_max - y_min).max(1e-4);
    let mut s = String::with_capacity(768);
    let _ = write!(s, "<svg viewBox=\"0 0 420 140\" class=\"chart-svg\">");
    let _ = write!(
        s,
        "<text x=\"10\" y=\"16\" fill=\"#94a3b8\" font-size=\"11\" font-family=\"ui-monospace,monospace\">{title}</text>"
    );
    let _ = write!(
        s,
        "<text x=\"262\" y=\"16\" fill=\"#38bdf8\" font-size=\"10\" font-family=\"ui-monospace,monospace\">■ Primary</text><text x=\"338\" y=\"16\" fill=\"#f59e0b\" font-size=\"10\" font-family=\"ui-monospace,monospace\">■ Compare</text>"
    );
    let draw_series = |out: &mut String, pts: &[(u32, f32)], color: &str, dash: &str| {
        if pts.len() >= 2 {
            let mut poly = String::new();
            for (i, &(_, v)) in pts.iter().enumerate() {
                let x = pad + (i as f32 / (pts.len() - 1) as f32) * (w - 2.0 * pad);
                let y = (h - pad) - ((v - y_min) / span).clamp(0.0, 1.0) * (h - 2.0 * pad - 12.0);
                let _ = write!(poly, "{x:.1},{y:.1} ");
            }
            let _ = write!(
                out,
                "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" stroke-dasharray=\"{dash}\" points=\"{poly}\"/>"
            );
        } else if let Some(&(_, v)) = pts.first() {
            let x = w * 0.5;
            let y = (h - pad) - ((v - y_min) / span).clamp(0.0, 1.0) * (h - 2.0 * pad - 12.0);
            let _ = write!(out, "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3.5\" fill=\"{color}\"/>");
        }
    };
    draw_series(&mut s, pts_a, "#38bdf8", "");
    draw_series(&mut s, pts_b, "#f59e0b", "5,3");
    s.push_str("</svg>");
    s
}

pub fn network_tab(
    index: &RunIndex,
    year: u32,
    mode: TranslationMode,
    has_compare: bool,
    net: &AgentNetworkPayload,
) -> Markup {
    let series: &[EvolutionPoint] = &net.evolution_series;
    let mass_pts: Vec<(u32, f32)> = series.iter().map(|p| (p.year, p.mean_mass_kg)).collect();
    let endo_pts: Vec<(u32, f32)> = series.iter().map(|p| (p.year, p.mean_homeothermy)).collect();
    let aff_pts: Vec<(u32, f32)> = series.iter().map(|p| (p.year, p.mean_affiliation)).collect();
    let pop_max = series.iter().map(|p| p.population).max().unwrap_or(1).max(1) as f32;
    let pop_pts: Vec<(u32, f32)> = series.iter().map(|p| (p.year, p.population as f32)).collect();
    let lineage_badge = if net.lineage_mode == "exact_provenance" {
        "Exact Birth Provenance (SQLite)"
    } else {
        "Genome64 Genetic Similarity (no SQLite birth provenance)"
    };
    let lineage_edge_kind = if net.lineage_mode == "exact_provenance" {
        "lineage"
    } else {
        "genetic_similarity"
    };

    let content = html! {
        div class="page-wrap" {
            div class="card" {
                h3 { "Agent Connections · Year " (year) " (" (net.nodes.len()) " / " (net.total_agents) " organisms)" }
                div class="filter-row" {
                    span class=(if net.lineage_mode == "exact_provenance" { "pill ok" } else { "pill warn" }) { (lineage_badge) }
                    label class="layer-opt" { input type="checkbox" data-edge-kind="tom_positive" checked; "TomModel Positive/Attachment" }
                    label class="layer-opt" { input type="checkbox" data-edge-kind="tom_fear" checked; "TomModel Fear" }
                    label class="layer-opt" { input type="checkbox" data-edge-kind=(lineage_edge_kind) checked; "Lineage / Genetic Similarity" }
                    @if net.lineage_mode != "exact_provenance" {
                        label class="layer-opt" { input type="checkbox" data-edge-kind="co_parent" checked; "Co-Parent Links" }
                    }
                    label class="layer-opt" { input type="checkbox" data-edge-kind="dialect"; "Shared Dialect" }
                }
                div class="grid-2" {
                    canvas id="network-canvas" class="graph-canvas" data-endpoint=(format!("/api/network/{year}?run=primary")) {}
                    div id="graph-inspector" class="card" style="margin:0;max-height:460px;overflow-y:auto" {
                        h3 { "Selected Organism" }
                        p style="color:var(--muted)" { "Click any node in the graph to inspect its biology, thoughts, signals, and bonds." }
                    }
                }
            }
            div class="card" {
                h3 { "Evolutionary Trait Trajectories (Y0 → Y" (index.latest_year()) ")" }
                div class="grid-2" {
                    (PreEscaped(render_svg_line_chart("Population", &pop_pts, "#38bdf8", 0.0, pop_max)))
                    (PreEscaped(render_svg_line_chart("Mean Body Mass (kg)", &mass_pts, "#34d399", 15.0, 120.0)))
                    (PreEscaped(render_svg_line_chart("Mean Homeothermy (0=ecto → 1=endo)", &endo_pts, "#fb7185", 0.0, 1.0)))
                    (PreEscaped(render_svg_line_chart("Mean Affiliation (-1=solitary → +1=social)", &aff_pts, "#f59e0b", -1.0, 1.0)))
                }
            }
        }
    };
    page_shell("network", index, year, mode, has_compare, content)
}

pub fn culture_tab(
    index: &RunIndex,
    year: u32,
    mode: TranslationMode,
    has_compare: bool,
    cult: &CultureNetworkPayload,
) -> Markup {
    let content = html! {
        div class="page-wrap" {
            div class="card" {
                h3 { "Culture & Mind Network · Year " (year) }
                div class="filter-row" {
                    label class="layer-opt" { input type="checkbox" data-edge-kind="uses_symbol" checked; "Community ↔ Shared Lexicon Symbol" }
                    label class="layer-opt" { input type="checkbox" data-edge-kind="practices_habit" checked; "Community ↔ Recurring Habit" }
                }
                div class="grid-2" {
                    canvas id="culture-canvas" class="graph-canvas" data-endpoint=(format!("/api/culture/{year}?run=primary")) {}
                    div id="graph-inspector" class="card" style="margin:0;max-height:460px;overflow-y:auto" {
                        h3 { "Cultural Node Inspector" }
                        p style="color:var(--muted)" { "Click any community, glyph, or habit node to inspect its details." }
                    }
                }
            }
            div class="card" {
                div class="filter-row" {
                    label for="culture-search" style="font-size:12px;color:var(--muted)" { "Search Glossary & Traditions:" }
                    input id="culture-search" type="search" placeholder="Filter glyphs, decoded GrammarExpr rules, or motor habits..."
                          style="flex:1;min-width:220px;max-width:460px;padding:6px 10px;border-radius:6px;border:1px solid var(--border);background:var(--bg);color:var(--fg)";
                }
            }
            div class="grid-2" {
                div class="card" {
                    h3 { "Shared Lexicon & Mark Glossary (" (cult.glossary.len()) ")" }
                    table data-culture-filter="true" {
                        thead { tr { th { "Glyph" } th { "ID" } th { "Bearers" } th { "Decoded GrammarExpr Rule" } } }
                        tbody {
                            @for g in cult.glossary.iter().take(40) {
                                tr {
                                    td { (PreEscaped(&g.glyph_svg)) }
                                    td style="font-family:var(--font-mono)" { "◈" (g.symbol_hex) }
                                    td { (g.bearers) }
                                    td { (g.translation) }
                                }
                            }
                        }
                    }
                }
                div class="card" {
                    h3 { "Top Recurring TypedOption Traditions (" (cult.top_habits.len()) ")" }
                    table data-culture-filter="true" {
                        thead { tr { th { "Motor Sequence" } th { "Bearers" } th { "Uses" } th { "Avg Reward" } } }
                        tbody {
                            @for h in cult.top_habits.iter().take(30) {
                                tr {
                                    td style="font-family:var(--font-mono)" { (h.sequence) }
                                    td { (h.bearers) }
                                    td { (h.total_uses) }
                                    td { (format!("{:+.2}", h.mean_reward)) }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    page_shell("culture", index, year, mode, has_compare, content)
}

pub fn lab_tab(
    index: &RunIndex,
    year: u32,
    mode: TranslationMode,
    compare: Option<&ComparePayload>,
) -> Markup {
    let repro_single = format_repro_command(&index.meta, index.latest_year().max(1), "world.sqlite");
    let content = html! {
        div class="page-wrap" {
            @if let Some(cmp) = compare {
                div class="card" {
                    h3 { "Counterfactual Ablation Diff (Primary vs. Compare)" }
                    div class="filter-row" {
                        @if cmp.ablation_diffs.is_empty() {
                            span class="pill" { "Identical ablation flags (seed/parameter comparison)" }
                        } @else {
                            @for (flag, a, b) in &cmp.ablation_diffs {
                                span class="pill warn" { (flag) ": primary=" (a) " vs compare=" (b) }
                            }
                        }
                        span class="pill" { "Aligned years: " (cmp.aligned_years.len()) }
                    }
                    div class="grid-2" {
                        div {
                            h3 { "Primary Repro CLI" }
                            div class="raw-box" { (cmp.repro_cmd_primary) }
                        }
                        div {
                            h3 { "Compare Repro CLI" }
                            div class="raw-box" { (cmp.repro_cmd_compare) }
                        }
                    }
                }
                div class="card" {
                    div class="filter-row" {
                        h3 style="margin:0" { "Synced Side-by-Side Maps (Pan & Zoom Locked · Year " (year) ")" }
                        @if !cmp.aligned_years.contains(&year) {
                            span class="pill warn" { "Note: Y" (format!("{year:03}")) " is not present in Compare archive" }
                        }
                        select id="lab-layer-select" {
                            option value="terrain" { "Terrain" }
                            option value="flora" { "Flora" }
                            option value="temperature" { "Temperature" }
                            option value="scent" { "Scent Plumes" }
                            option value="pathogens" { "Pathogens" }
                            option value="structures" { "Structures" }
                        }
                    }
                    div class="lab-maps" {
                        div class="canvas-wrap" { canvas id="lab-map-primary" {} }
                        div class="canvas-wrap" { canvas id="lab-map-compare" {} }
                    }
                }
                @let pop_p: Vec<(u32, f32)> = cmp.series.iter().map(|pt| (pt.year, pt.primary_pop as f32)).collect();
                @let pop_c: Vec<(u32, f32)> = cmp.series.iter().map(|pt| (pt.year, pt.compare_pop as f32)).collect();
                @let pop_max = pop_p.iter().chain(pop_c.iter()).map(|p| p.1).fold(1.0_f32, f32::max);
                @let asm_p: Vec<(u32, f32)> = cmp.series.iter().map(|pt| (pt.year, pt.primary_assemblies as f32)).collect();
                @let asm_c: Vec<(u32, f32)> = cmp.series.iter().map(|pt| (pt.year, pt.compare_assemblies as f32)).collect();
                @let asm_max = asm_p.iter().chain(asm_c.iter()).map(|p| p.1).fold(1.0_f32, f32::max);
                @let opt_p: Vec<(u32, f32)> = cmp.series.iter().map(|pt| (pt.year, pt.primary_options as f32)).collect();
                @let opt_c: Vec<(u32, f32)> = cmp.series.iter().map(|pt| (pt.year, pt.compare_options as f32)).collect();
                @let opt_max = opt_p.iter().chain(opt_c.iter()).map(|p| p.1).fold(1.0_f32, f32::max);
                @let dial_p: Vec<(u32, f32)> = cmp.series.iter().map(|pt| (pt.year, pt.primary_dialect_div)).collect();
                @let dial_c: Vec<(u32, f32)> = cmp.series.iter().map(|pt| (pt.year, pt.compare_dialect_div)).collect();
                @let dial_max = dial_p.iter().chain(dial_c.iter()).map(|p| p.1).fold(0.25_f32, f32::max);
                div class="card" {
                    h3 { "Overlaid Divergence Curves (Primary vs. Compare)" }
                    div class="grid-2" {
                        (PreEscaped(render_svg_dual_chart("Population", &pop_p, &pop_c, 0.0, pop_max)))
                        (PreEscaped(render_svg_dual_chart("Live Assemblies", &asm_p, &asm_c, 0.0, asm_max)))
                        (PreEscaped(render_svg_dual_chart("Active Options (Mind)", &opt_p, &opt_c, 0.0, opt_max)))
                        (PreEscaped(render_svg_dual_chart("Mean Dialect Divergence", &dial_p, &dial_c, 0.0, dial_max)))
                    }
                }
                div class="card" {
                    h3 { "Aligned Yearly Divergence Table" }
                    table {
                        thead {
                            tr {
                                th { "Year" } th { "Pop (P / C)" } th { "Births (P / C)" }
                                th { "Assemblies (P / C)" } th { "Options (P / C)" }
                                th { "Grammar (P / C)" } th { "Max T °C (P / C)" } th { "Dialect Div (P / C)" }
                            }
                        }
                        tbody {
                            @for pt in &cmp.series {
                                tr {
                                    td { "Y" (format!("{:03}", pt.year)) }
                                    td { (pt.primary_pop) " / " (pt.compare_pop) }
                                    td { (pt.primary_births) " / " (pt.compare_births) }
                                    td { (pt.primary_assemblies) " / " (pt.compare_assemblies) }
                                    td { (pt.primary_options) " / " (pt.compare_options) }
                                    td { (pt.primary_grammar) " / " (pt.compare_grammar) }
                                    td { (format!("{:.1} / {:.1}", pt.primary_max_t, pt.compare_max_t)) }
                                    td { (format!("{:.2} / {:.2}", pt.primary_dialect_div, pt.compare_dialect_div)) }
                                }
                            }
                        }
                    }
                }
            } @else {
                div class="card" {
                    h3 { "Lab / Counterfactual Ablation Comparison" }
                    p class="narrative-text" {
                        "Single archive loaded (no " code { "--compare" } " run supplied). Launch "
                        code { "unosim-cli view --archive primary.sqlite --compare ablated.sqlite" }
                        " to unlock side-by-side counterfactual charts and synced maps."
                    }
                    h3 { "Local Reproduction Command" }
                    div class="raw-box" { (repro_single) }
                }
            }
        }
    };
    page_shell("lab", index, year, mode, compare.is_some(), content)
}

pub fn tile_partial(
    x: u16,
    y: u16,
    base: &BaseTileStrata,
    dyn_tile: Option<&DynamicTileState>,
    mark_count: usize,
    item_count: usize,
    mode: TranslationMode,
) -> Markup {
    let block = translate_tile(x, y, base, dyn_tile, mark_count, item_count);
    html! {
        h3 { "Tile (" (x) ", " (y) ")" }
        (render_block(&block, mode))
    }
}

pub fn agent_partial(
    year: u32,
    hot: &HotAgentState,
    cold: &ColdAgentMind,
    held: Option<&(MatterComp, PhysicalGeometry, f32)>,
    path: &[(u32, u16, u16)],
    communities: &[String],
    mode: TranslationMode,
) -> Markup {
    let block = translate_agent(year, hot, cold, held, path, communities);
    let path_json = serde_json::to_string(path).unwrap_or_else(|_| "[]".to_string());
    let mut opts: Vec<_> = cold.options.iter().filter(|o| o.occupied).collect();
    opts.sort_by(|a, b| b.uses.cmp(&a.uses));
    let mut lex: Vec<_> = cold.lexicon.iter().filter(|l| l.occupied).collect();
    lex.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let mut bonds: Vec<_> = cold.tom_models.iter().filter(|m| m.occupied && m.agent.is_some()).collect();
    bonds.sort_by(|a, b| b.attachment.total_cmp(&a.attachment));

    html! {
        div data-path-json=(path_json) data-path-label=(format!("Organism #{}", hot.id.as_u64())) {
            h3 { "Organism #" (hot.id.as_u64()) }
            @for cid in communities {
                a class="pill" data-partial="1" href=(format!("/partial/community/{cid}?year={year}&mode={}", mode.key())) { (cid) }
            }
            (render_block(&block, mode))

            h3 { "Top Learned Thoughts / Routines (" (opts.len()) ")" }
            @for o in opts.iter().take(6) {
                p style="font-size:12px;margin:4px 0" { (translate_option(o)) }
            }

            h3 { "Lexicon & Signals (" (lex.len()) ")" }
            @for l in lex.iter().take(6) {
                div style="display:flex;align-items:center;gap:8px;margin:4px 0;font-size:12px" {
                    (PreEscaped(render_glyph_svg(l.symbol_bits, 22)))
                    span { (translate_grammar_expr(&cold.grammar, l.expr_idx, 0)) }
                }
            }

            h3 { "TomModel Peer Bonds (" (bonds.len()) ")" }
            @for tm in bonds.iter().take(6) {
                @if let Some(pid) = tm.agent {
                    div style="font-size:12px;margin:3px 0" {
                        a data-partial="1" href=(format!("/partial/agent/{}?year={year}&mode={}", pid.as_u64(), mode.key())) {
                            "#" (pid.as_u64())
                        }
                        " · val " (format!("{:+.2}", tm.valence_ema))
                        " · att " (format!("{:.2}", tm.attachment))
                        " · fear " (format!("{:.2}", tm.fear))
                    }
                }
            }
        }
    }
}

pub fn community_partial(
    c: &CommunityCluster,
    path: &[(u32, f32, f32, usize)],
    mode: TranslationMode,
) -> Markup {
    let block = translate_community(c, path);
    let pts: Vec<(u32, f32, f32)> = path.iter().map(|&(y, x, yy, _)| (y, x, yy)).collect();
    let path_json = serde_json::to_string(&pts).unwrap_or_else(|_| "[]".to_string());
    let layer_cls = match c.layer {
        CommunityLayer::Social => "social",
        CommunityLayer::Dialect => "dialect",
        CommunityLayer::Spatial => "spatial",
    };
    html! {
        div data-path-json=(path_json) data-path-label=(c.id) {
            h3 { (c.layer.label()) " · " (c.id) }
            span class=(format!("pill {layer_cls}")) { (c.members.len()) " members" }
            span class="pill" { (path.len()) " tracked years" }
            (render_block(&block, mode))
            h3 { "Members" }
            div {
                @for &mid in c.members.iter().take(30) {
                    a class="pill" data-partial="1" href=(format!("/partial/agent/{mid}?year={}&mode={}", c.year, mode.key())) {
                        "#" (mid)
                    }
                }
            }
        }
    }
}

pub fn assembly_partial(asm: &StructuralAssembly, mode: TranslationMode) -> Markup {
    let block = translate_assembly(asm);
    let svg = render_assembly_svg(asm);
    html! {
        h3 { "Physical Assembly #" (asm.id.as_u64()) }
        (PreEscaped(svg))
        (render_block(&block, mode))
    }
}
