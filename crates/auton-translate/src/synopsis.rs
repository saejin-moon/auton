//! 6-chapter `WORLD STORY` deterministic narrative synthesis.

use crate::TranslateError;
use crate::store::WorldStore;
use serde::{Deserialize, Serialize};

pub const CHAPTER_COUNT: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorySpot {
    pub label: String,
    pub year: u32,
    pub x: u16,
    pub y: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorySubchapter {
    pub id: String,
    pub title: String,
    pub body: String,
    pub metrics: Vec<(String, String)>,
    pub spots: Vec<StorySpot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoryChapter {
    pub id: String,
    #[serde(serialize_with = "crate::types::serde_helpers::chapter_numeral::serialize")]
    pub numeral: &'static str,
    pub title: String,
    pub lead: String,
    pub subchapters: Vec<StorySubchapter>,
}

impl<'de> Deserialize<'de> for StoryChapter {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct RawStoryChapter {
            id: String,
            numeral: String,
            title: String,
            lead: String,
            subchapters: Vec<StorySubchapter>,
        }
        let raw = RawStoryChapter::deserialize(deserializer)?;
        let numeral: &'static str = match raw.numeral.as_str() {
            "I" => "I",
            "II" => "II",
            "III" => "III",
            "IV" => "IV",
            "V" => "V",
            "VI" => "VI",
            other => {
                return Err(serde::de::Error::custom(format!(
                    "invalid chapter numeral {other:?}; expected I..VI"
                )));
            }
        };
        Ok(Self {
            id: raw.id,
            numeral,
            title: raw.title,
            lead: raw.lead,
            subchapters: raw.subchapters,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldSynopsis {
    pub world_seed: u64,
    pub width: u16,
    pub height: u16,
    pub start_year: u32,
    pub latest_year: u32,
    pub headline: String,
    pub chapters: Vec<StoryChapter>,
}

pub fn synthesize_world_story(store: &WorldStore) -> Result<WorldSynopsis, TranslateError> {
    let idx = store.primary()?;
    let start_year = idx.years.first().copied().unwrap_or(0);
    let latest_year = idx.years.last().copied().unwrap_or(start_year);
    let first_sum = idx.summaries.get(&start_year);
    let last_sum = idx.summaries.get(&latest_year);

    let peak_pop = idx
        .summaries
        .values()
        .map(|s| (s.population, s.year))
        .max()
        .unwrap_or((0, start_year));

    let peak_temp = idx
        .summaries
        .values()
        .map(|s| (s.max_temp_c, s.year))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((0.0, start_year));

    let mut spots_climate = Vec::new();
    if idx.has_localized_peaks
        && let Some(p) = idx.peaks.get(&peak_temp.1)
    {
        spots_climate.push(StorySpot {
            label: "Peak thermal tile".to_string(),
            year: peak_temp.1,
            x: p.max_temp_x,
            y: p.max_temp_y,
        });
    }

    let last_pop = last_sum.map(|s| s.population).unwrap_or(0);
    let start_pop = first_sum.map(|s| s.population).unwrap_or(0);
    let last_mass = last_sum.map(|s| s.mean_body_mass_kg).unwrap_or(0.0);
    let last_homeo = last_sum.map(|s| s.mean_homeothermy).unwrap_or(0.0);
    let last_asm = last_sum.map(|s| s.live_assemblies).unwrap_or(0);
    let last_marks = last_sum.map(|s| s.active_marks).unwrap_or(0);
    let last_lex = last_sum.map(|s| s.lexicon_bindings_total).unwrap_or(0);
    let last_div = last_sum.map(|s| s.mean_dialect_divergence).unwrap_or(0.0);
    let last_val = last_sum.map(|s| s.mean_valence).unwrap_or(0.0);
    let last_att = last_sum.map(|s| s.mean_attachment).unwrap_or(0.0);

    let chapters = vec![
        StoryChapter {
            id: "landscape".to_string(),
            numeral: "I",
            title: "The Land & Shifting Climate".to_string(),
            lead: format!(
                "A {}x{} grid spanning {} to {} simulated years under {:.1} C warm-edge forcing.",
                idx.meta.grid_width,
                idx.meta.grid_height,
                start_year,
                latest_year,
                idx.meta.climate.warm_edge_temp_c
            ),
            subchapters: vec![StorySubchapter {
                id: "climate_bounds".to_string(),
                title: "Thermal Extremes".to_string(),
                body: format!(
                    "Surface temperatures peaked at {:.1} C in year {}.",
                    peak_temp.0, peak_temp.1
                ),
                metrics: vec![
                    ("Warm edge".to_string(), format!("{:.1} C", idx.meta.climate.warm_edge_temp_c)),
                    ("Peak temp".to_string(), format!("{:.1} C", peak_temp.0)),
                ],
                spots: spots_climate,
            }],
        },
        StoryChapter {
            id: "population".to_string(),
            numeral: "II",
            title: "Population, Waves & Migrations".to_string(),
            lead: format!(
                "Census moved from {start_pop} individuals in year {start_year} to {last_pop} in year {latest_year}."
            ),
            subchapters: vec![StorySubchapter {
                id: "census_arc".to_string(),
                title: "Census Trajectory".to_string(),
                body: format!(
                    "Peak recorded count reached {} individuals during year {}.",
                    peak_pop.0, peak_pop.1
                ),
                metrics: vec![
                    ("Start pop".to_string(), start_pop.to_string()),
                    ("Latest pop".to_string(), last_pop.to_string()),
                    ("Peak pop".to_string(), peak_pop.0.to_string()),
                ],
                spots: Vec::new(),
            }],
        },
        StoryChapter {
            id: "physiology".to_string(),
            numeral: "III",
            title: "Bodies, Foraging & Thermal Traits".to_string(),
            lead: format!(
                "By year {latest_year}, mean body mass measured {last_mass:.1} kg with homeothermy {last_homeo:.2}."
            ),
            subchapters: vec![StorySubchapter {
                id: "trait_means".to_string(),
                title: "Morphology Means".to_string(),
                body: "Trait averages track survival pressure across shifting thermal gradients."
                    .to_string(),
                metrics: vec![
                    ("Mean mass".to_string(), format!("{last_mass:.1} kg")),
                    ("Homeothermy".to_string(), format!("{last_homeo:.2}")),
                ],
                spots: Vec::new(),
            }],
        },
        StoryChapter {
            id: "built".to_string(),
            numeral: "IV",
            title: "Built Enclosures, Vessels & Mechanisms".to_string(),
            lead: format!("Year {latest_year} recorded {last_asm} persistent physical assemblies."),
            subchapters: vec![StorySubchapter {
                id: "assemblies_overview".to_string(),
                title: "Composite Objects".to_string(),
                body: "Coupled material assemblies persist on the grid independently of their makers."
                    .to_string(),
                metrics: vec![("Live assemblies".to_string(), last_asm.to_string())],
                spots: Vec::new(),
            }],
        },
        StoryChapter {
            id: "societies".to_string(),
            numeral: "V",
            title: "Social Ties & Regional Groupings".to_string(),
            lead: format!(
                "Recorded mean social valence stood at {last_val:.2} with attachment {last_att:.2}."
            ),
            subchapters: vec![StorySubchapter {
                id: "ties_summary".to_string(),
                title: "Bond Metrics".to_string(),
                body: "Groupings emerge independently from positive interaction ties, dialect drift, and spatial density."
                    .to_string(),
                metrics: vec![
                    ("Mean valence".to_string(), format!("{last_val:.2}")),
                    ("Mean attachment".to_string(), format!("{last_att:.2}")),
                ],
                spots: Vec::new(),
            }],
        },
        StoryChapter {
            id: "culture".to_string(),
            numeral: "VI",
            title: "Surface Marks, Signs & Shared Habits".to_string(),
            lead: format!(
                "Year {latest_year} retained {last_marks} surface marks and {last_lex} lexicon bindings."
            ),
            subchapters: vec![StorySubchapter {
                id: "semiotics_summary".to_string(),
                title: "Signal Divergence".to_string(),
                body: format!("Mean dialect divergence stood at {last_div:.3}."),
                metrics: vec![
                    ("Active marks".to_string(), last_marks.to_string()),
                    ("Lexicon bindings".to_string(), last_lex.to_string()),
                    ("Dialect divergence".to_string(), format!("{last_div:.3}")),
                ],
                spots: Vec::new(),
            }],
        },
    ];

    Ok(WorldSynopsis {
        world_seed: idx.meta.world_seed,
        width: idx.meta.grid_width as u16,
        height: idx.meta.grid_height as u16,
        start_year,
        latest_year,
        headline: format!(
            "Seed {} ({start_year}..{latest_year}): {last_pop} individuals, {last_asm} assemblies",
            idx.meta.world_seed
        ),
        chapters,
    })
}
