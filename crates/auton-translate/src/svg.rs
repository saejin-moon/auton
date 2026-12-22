//! Procedural inline SVG renderers for physical assemblies and symmetric glyphs.

use crate::types::{AssemblyJointDto, AssemblyNodeDto, BondKind, JointKindDto};

fn bond_fill(bond: BondKind) -> &'static str {
    match bond {
        BondKind::Metallic => "#9aa5b4",
        BondKind::CovalentNetwork => "#7f8c6d",
        BondKind::IonicBrine => "#4ea3c4",
        BondKind::MolecularOrg => "#b08968",
        BondKind::Gas => "#cfd8dc",
    }
}

fn joint_name(kind: JointKindDto) -> &'static str {
    match kind {
        JointKindDto::Rigid => "rigid",
        JointKindDto::AxleHinge => "axle_hinge",
        JointKindDto::FlexibleTether => "flexible_tether",
        JointKindDto::SealedCavity => "sealed_cavity",
        JointKindDto::ConductiveTouch => "conductive_touch",
        JointKindDto::CompliantGap => "compliant_gap",
    }
}

pub fn render_assembly_svg(nodes: &[AssemblyNodeDto], joints: &[AssemblyJointDto]) -> String {
    let mut s = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 260 200\" width=\"260\" height=\"200\">",
    );
    s.push_str("<rect width=\"260\" height=\"200\" fill=\"#12161c\" rx=\"4\"/>");

    if nodes.is_empty() {
        s.push_str(
            "<text x=\"130\" y=\"104\" text-anchor=\"middle\" fill=\"#6c7a89\" font-size=\"12\">empty assembly</text></svg>",
        );
        return s;
    }

    let n = nodes.len();
    let mut positions: Vec<(f32, f32)> = Vec::with_capacity(n);
    for i in 0..n {
        if n == 1 {
            positions.push((130.0, 100.0));
        } else {
            let angle = (i as f32) * core::f32::consts::TAU / (n as f32) - core::f32::consts::FRAC_PI_2;
            let radius = 52.0f32;
            positions.push((130.0 + angle.cos() * radius, 100.0 + angle.sin() * radius));
        }
    }

    // Draw joints
    for j in joints {
        let (Some(&(x1, y1)), Some(&(x2, y2))) =
            (positions.get(j.a as usize), positions.get(j.b as usize))
        else {
            continue;
        };
        let stroke = if j.snapped { "#ff5c5c" } else { "#cbd5e1" };
        let dash = match j.kind {
            JointKindDto::FlexibleTether => " stroke-dasharray=\"4,3\"",
            JointKindDto::CompliantGap => " stroke-dasharray=\"2,3\"",
            _ => "",
        };
        s.push_str(&format!(
            "<line x1=\"{x1:.1}\" y1=\"{y1:.1}\" x2=\"{x2:.1}\" y2=\"{y2:.1}\" stroke=\"{stroke}\" stroke-width=\"2\"{dash} data-joint=\"{}\"/>",
            joint_name(j.kind)
        ));
    }

    // Draw nodes from continuous geometry
    for (i, node) in nodes.iter().enumerate() {
        let (cx, cy) = positions[i];
        let base_r = (node.volume_m3.max(0.001).cbrt() * 62.0).clamp(10.0, 34.0);
        let ecc = node.eccentricity.clamp(0.0, 0.85);
        let rx = base_r * (1.0 + ecc * 0.45);
        let ry = base_r * (1.0 - ecc * 0.35);
        let fill = bond_fill(node.bond);

        if node.temp_k > 450.0 {
            let glow_color = if node.temp_k > 1000.0 {
                "#ff7b29"
            } else {
                "#d9534f"
            };
            s.push_str(&format!(
                "<ellipse cx=\"{cx:.1}\" cy=\"{cy:.1}\" rx=\"{:.1}\" ry=\"{:.1}\" fill=\"{glow_color}\" opacity=\"0.35\" data-heat-glow=\"true\"/>",
                rx + 6.0,
                ry + 6.0
            ));
        }

        s.push_str(&format!(
            "<ellipse cx=\"{cx:.1}\" cy=\"{cy:.1}\" rx=\"{rx:.1}\" ry=\"{ry:.1}\" fill=\"{fill}\" stroke=\"#e2e8f0\" stroke-width=\"1.2\"/>"
        ));

        if node.hollowness > 0.25 {
            let irx = (rx * node.hollowness.clamp(0.2, 0.78)).max(2.0);
            let iry = (ry * node.hollowness.clamp(0.2, 0.78)).max(2.0);
            let cav_fill = if node.fluid_grams > 0.0 {
                bond_fill(node.fluid_bond)
            } else {
                "#0f172a"
            };
            s.push_str(&format!(
                "<ellipse cx=\"{cx:.1}\" cy=\"{cy:.1}\" rx=\"{irx:.1}\" ry=\"{iry:.1}\" fill=\"{cav_fill}\" data-cavity=\"true\"/>"
            ));
        }
    }

    s.push_str("</svg>");
    s
}

/// Deterministic symmetric 3x3 glyph SVG hashed from `bits`, clamped to `16..=96` px.
pub fn render_glyph_svg(bits: u64, size_px: u32) -> String {
    let sz = size_px.clamp(16, 96);
    let mut h = bits ^ (bits >> 33);
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;

    let hue = (h % 360) as u32;
    let color = format!("hsl({hue}, 75%, 65%)");

    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 3 3\" width=\"{sz}\" height=\"{sz}\">"
    );
    s.push_str("<rect width=\"3\" height=\"3\" fill=\"#141920\" rx=\"0.3\"/>");

    // Left + middle columns mirrored onto right column for vertical symmetry.
    let mut bit_idx = 0u32;
    for row in 0..3u32 {
        for col in 0..2u32 {
            let on = ((h >> bit_idx) & 1) == 1 || (row == 1 && col == 1 && h == 0);
            bit_idx += 1;
            if on {
                s.push_str(&format!(
                    "<rect x=\"{col}\" y=\"{row}\" width=\"1\" height=\"1\" fill=\"{color}\"/>"
                ));
                if col == 0 {
                    s.push_str(&format!(
                        "<rect x=\"2\" y=\"{row}\" width=\"1\" height=\"1\" fill=\"{color}\"/>"
                    ));
                }
            }
        }
    }

    s.push_str("</svg>");
    s
}
