//! Minimal `maud` desktop shell serving the 1990s pure-canvas `unosim-translate` workstation.
//! All UI chrome, beveled floating windows, maps, graphs, and charts render pixel-exact onto `<canvas>`.

use crate::index::RunIndex;
use maud::{DOCTYPE, Markup, html};

pub fn desktop_shell(index: &RunIndex) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { "UNOSIM // WORKSTATION · " (index.meta.grid_width) "x" (index.meta.grid_height) " · SEED " (index.meta.world_seed) }
                link rel="stylesheet" href="/assets/style.css";
            }
            body {
                canvas id="screen" {}
                input id="kbd-bridge" type="text" autocomplete="off" spellcheck="false" aria-label="Search filter";
                script src="/assets/font5x7.js" {}
                script src="/assets/sim90s.js" {}
            }
        }
    }
}
