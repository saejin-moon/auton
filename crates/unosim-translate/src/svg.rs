//! Procedural SVG renderer for continuous `StructuralAssembly` artifacts and
//! deterministic `Lexicon`/`PhysicalMark` geometric glyphs (zero hardcoded tool icons).

use std::fmt::Write;
use unosim_ca::{BondPhase, Element, JointKind, MatterComp, StructuralAssembly};
use unosim_core::math::{cbrtf, cosf, sinf};

fn matter_color(comp: &MatterComp) -> &'static str {
    let mut best_el = Element::Si as u8;
    let mut best_g = 0.0_f32;
    for s in 0..comp.grams.len() {
        if comp.grams[s] > best_g {
            best_g = comp.grams[s];
            best_el = comp.ids[s];
        }
    }
    if comp.bond == BondPhase::MolecularOrg {
        return "#6b8e4e";
    }
    if comp.bond == BondPhase::IonicBrine {
        return "#3b8ec2";
    }
    match best_el {
        x if x == Element::Fe as u8 => "#7f8c9a",
        x if x == Element::Cu as u8 => "#c87544",
        x if x == Element::Au as u8 => "#e2b73b",
        x if x == Element::Ag as u8 => "#cfd8dc",
        x if x == Element::Sn as u8 || x == Element::Zn as u8 || x == Element::Al as u8 => "#a8b4bf",
        x if x == Element::C as u8 => "#3a3a3d",
        x if x == Element::S as u8 => "#d4c34f",
        x if x == Element::Si as u8 => "#b8a88a",
        x if x == Element::Ca as u8 || x == Element::Na as u8 => "#dcd6c8",
        _ => "#8f8a82",
    }
}

/// Render a standalone inline SVG of a physical `StructuralAssembly` derived directly from
/// continuous `PhysicalGeometry`, `MatterComp`, `JointKind`, cavity fluids, and temperature.
pub fn render_assembly_svg(asm: &StructuralAssembly) -> String {
    let w = 260.0_f32;
    let h = 200.0_f32;
    let cx = w * 0.5;
    let cy = h * 0.5;
    let n = asm.nodes.len();
    let mut coords = Vec::with_capacity(n);
    if n == 1 {
        coords.push((cx, cy));
    } else if n > 1 {
        let radius = (42.0 + (n as f32).min(12.0) * 3.0).min(72.0);
        for i in 0..n {
            let ang = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::TAU / (n as f32);
            coords.push((cx + radius * cosf(ang), cy + radius * sinf(ang)));
        }
    }

    let mut out = String::with_capacity(1024);
    let _ = write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 260 200\" width=\"260\" height=\"200\" class=\"artifact-svg\">"
    );
    out.push_str("<rect x=\"0\" y=\"0\" width=\"260\" height=\"200\" rx=\"8\" fill=\"#12161d\"/>");

    // Render physical joints first
    for j in &asm.joints {
        let (a, b) = (j.a as usize, j.b as usize);
        if a >= coords.len() || b >= coords.len() {
            continue;
        }
        let (x1, y1) = coords[a];
        let (x2, y2) = coords[b];
        let (stroke, dash, width, jname) = match j.kind {
            JointKind::Rigid => ("#9aa8b8", "", "4", "Rigid"),
            JointKind::AxleHinge => ("#6ec6ff", "", "2.5", "AxleHinge"),
            JointKind::FlexibleTether => ("#d4a36a", "5,3", "2", "FlexibleTether"),
            JointKind::SealedCavity => ("#7fd1ae", "", "5", "SealedCavity"),
            JointKind::ConductiveTouch => ("#e89c4c", "2,2", "3", "ConductiveTouch"),
            JointKind::CompliantGap => ("#c792ea", "3,3", "2.5", "CompliantGap"),
        };
        let dash_attr = if dash.is_empty() {
            String::new()
        } else {
            format!(" stroke-dasharray=\"{dash}\"")
        };
        let _ = write!(
            out,
            "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{}\" stroke-width=\"{}\"{} data-joint=\"{}\"/>",
            x1, y1, x2, y2, stroke, width, dash_attr, jname
        );
        if j.kind == JointKind::AxleHinge {
            let _ = write!(
                out,
                "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"4\" fill=\"#12161d\" stroke=\"#6ec6ff\" stroke-width=\"1.8\"/>",
                (x1 + x2) * 0.5,
                (y1 + y2) * 0.5
            );
        }
    }

    // Render physical matter nodes
    for (idx, node) in asm.nodes.iter().enumerate() {
        let (nx, ny) = coords[idx];
        let r_base = (cbrtf(node.geom.volume_m3.max(1e-5)) * 120.0).clamp(11.0, 24.0);
        let rx = (r_base * (1.0 + 0.55 * node.geom.eccentricity)).clamp(10.0, 32.0);
        let ry = (r_base * (1.0 - 0.35 * node.geom.eccentricity)).clamp(7.0, 24.0);
        let color = matter_color(&node.comp);
        let hot = node.temp_k > 450.0;
        if hot {
            let glow_col = if node.temp_k > 1000.0 { "#fff1a8" } else { "#ff6b35" };
            let _ = write!(
                out,
                "<ellipse cx=\"{:.1}\" cy=\"{:.1}\" rx=\"{:.1}\" ry=\"{:.1}\" fill=\"{}\" opacity=\"0.35\" data-heat-glow=\"true\"/>",
                nx,
                ny,
                rx + 6.0,
                ry + 6.0,
                glow_col
            );
        }
        // Sharp edges render as a faceted diamond/polygon; blunt shapes render as an ellipse
        if node.geom.edge_radius_m < 0.015 {
            let _ = write!(
                out,
                "<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\" fill=\"{}\" stroke=\"#e5edf5\" stroke-width=\"1.2\"/>",
                nx,
                ny - ry,
                nx + rx,
                ny,
                nx,
                ny + ry,
                nx - rx,
                ny,
                color
            );
        } else {
            let _ = write!(
                out,
                "<ellipse cx=\"{:.1}\" cy=\"{:.1}\" rx=\"{:.1}\" ry=\"{:.1}\" fill=\"{}\" stroke=\"#cbd5e1\" stroke-width=\"1.2\"/>",
                nx, ny, rx, ry, color
            );
        }
        // Hollow vessel cavity cutout + optional fluid fill
        if node.geom.hollowness > 0.30 {
            let filled = node.cavity_fluid.total_grams() > 1.0;
            let fill_c = if filled {
                if node.cavity_fluid.bond == BondPhase::IonicBrine {
                    "#38bdf8"
                } else {
                    "#a3e635"
                }
            } else {
                "#12161d"
            };
            let _ = write!(
                out,
                "<ellipse cx=\"{:.1}\" cy=\"{:.1}\" rx=\"{:.1}\" ry=\"{:.1}\" fill=\"{}\" stroke=\"#94a3b8\" stroke-width=\"0.9\" data-cavity=\"{}\"/>",
                nx,
                ny,
                (rx * 0.55).max(4.0),
                (ry * 0.55).max(4.0),
                fill_c,
                if filled { "filled" } else { "empty" }
            );
        }
    }

    out.push_str("</svg>");
    out
}

/// Deterministic symmetric 3×3 geometric glyph SVG hashed from `waveform_bits` or `motif_bits`.
pub fn render_glyph_svg(bits: u64, size_px: u32) -> String {
    let sz = size_px.clamp(16, 96);
    let mut out = String::with_capacity(384);
    let hue = (bits % 360) as u32;
    let _ = write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" width=\"{sz}\" height=\"{sz}\" class=\"glyph-svg\">"
    );
    out.push_str("<rect x=\"1\" y=\"1\" width=\"22\" height=\"22\" rx=\"4\" fill=\"#171c26\" stroke=\"#334155\" stroke-width=\"1\"/>");
    // Symmetric 3-column × 3-row pattern (columns 0 and 2 mirrored for recognizable cultural motifs)
    for row in 0..3u32 {
        for col in 0..2u32 {
            let bit_idx = (row * 2 + col) as u64;
            if ((bits >> bit_idx) & 1) == 1 || (row == 1 && col == 1) {
                let x = 5 + col * 5;
                let y = 5 + row * 5;
                let _ = write!(
                    out,
                    "<rect x=\"{x}\" y=\"{y}\" width=\"4\" height=\"4\" rx=\"1\" fill=\"hsl({hue},70%,62%)\"/>"
                );
                if col == 0 {
                    let mx = 5 + 2 * 5;
                    let _ = write!(
                        out,
                        "<rect x=\"{mx}\" y=\"{y}\" width=\"4\" height=\"4\" rx=\"1\" fill=\"hsl({hue},70%,62%)\"/>"
                    );
                }
            }
        }
    }
    out.push_str("</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unosim_ca::{
        AssemblyId, AssemblyNode, BondPhase, Element, JointKind, MatterComp, PhysicalGeometry,
        StructuralAssembly,
    };

    #[test]
    fn assembly_svg_renders_hollow_cavity_conductive_joint_and_heat_glow() {
        let mut asm = StructuralAssembly::new(AssemblyId::new(1, 1), 10.0, 10.0, 5.0);
        let cu = MatterComp::from_pairs(&[(Element::Cu, 600.0)], 0.0, 0.9, BondPhase::Metallic);
        let mut g_hollow = PhysicalGeometry::from_matter(&cu, 600.0);
        g_hollow.hollowness = 0.7;
        let fluid = MatterComp::from_pairs(
            &[(Element::C, 100.0), (Element::H, 20.0), (Element::O, 100.0)],
            0.0,
            0.2,
            BondPhase::MolecularOrg,
        );
        let a = asm
            .add_node(AssemblyNode {
                comp: cu,
                geom: g_hollow,
                temp_k: 650.0,
                cavity_fluid: fluid,
                ..Default::default()
            })
            .unwrap();
        let b = asm
            .add_node(AssemblyNode {
                comp: cu,
                geom: PhysicalGeometry::from_matter(&cu, 300.0),
                temp_k: 300.0,
                ..Default::default()
            })
            .unwrap();
        asm.bind(a, b, JointKind::ConductiveTouch, 0.3, 1200.0);
        asm.rebuild_topology_cache();
        let svg = render_assembly_svg(&asm);
        assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"));
        assert!(svg.contains("data-joint=\"ConductiveTouch\""));
        assert!(svg.contains("data-cavity=\"filled\""));
        assert!(svg.contains("data-heat-glow=\"true\""));
        let glyph = render_glyph_svg(0xDEAD_BEEF_1234_5678, 28);
        assert!(glyph.starts_with("<svg") && glyph.ends_with("</svg>"));
    }
}
