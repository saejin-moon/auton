//! localhost-only read-only axum http server

use crate::TranslateError;
use crate::cluster::{CommunityLayer, cluster_color};
use crate::compare::{build_comparison, format_repro_command};
use crate::graphs::{build_agent_network, build_culture_network};
use crate::raster::{
    DEFAULT_TILE_METERS, MAX_AGENTS_BIN_RECORDS, MAX_XYZ_ZOOM, RasterLayer, encode_agents_bin,
    render_raster_with_tile_meters, render_xyz_tile_with_tile_meters,
};
use crate::store::{RunSlot, WorldStore};
use crate::synopsis::synthesize_world_story;
use crate::translate::{
    biome_name, format_agent_handle, format_symbol_hex, synthesize_chronicle, translate_community,
};
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, Response, StatusCode, header};
use axum::response::{Html, IntoResponse, Json};
use axum::routing::get;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

const STYLE_CSS: &str = include_str!("../assets/style.css");
const FONT_JS: &str = include_str!("../assets/font5x7.js");
const SIM90S_JS: &str = include_str!("../assets/sim90s.js");

const CSP_HEADER: &str = "default-src 'self' 'unsafe-inline' data:";
const MAX_OVERLAY_LINKS: usize = 512;
const MAX_OVERLAY_BRIDGES: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerConfig {
    pub bind: IpAddr,
    pub port: u16,
    pub allow_non_loopback: bool,
    pub max_agents_bin: usize,
    pub max_xyz_zoom: u8,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8080,
            allow_non_loopback: false,
            max_agents_bin: MAX_AGENTS_BIN_RECORDS,
            max_xyz_zoom: MAX_XYZ_ZOOM,
        }
    }
}

#[derive(Clone)]
struct AppState {
    store: Arc<WorldStore>,
    config: ServerConfig,
}

#[derive(Debug, Deserialize)]
struct RunQuery {
    run: Option<String>,
    bbox: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TileQuery {
    year: Option<u32>,
    x: Option<u16>,
    y: Option<u16>,
    run: Option<String>,
}

fn parse_slot(run: Option<&str>) -> RunSlot {
    match run.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("compare") => RunSlot::Compare,
        _ => RunSlot::Primary,
    }
}

fn parse_bbox(raw: Option<&str>) -> Result<Option<(f32, f32, f32, f32)>, TranslateError> {
    let Some(s) = raw else {
        return Ok(None);
    };
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 4 {
        return Err(TranslateError::InvalidQueryParam {
            name: "bbox",
            value: s.to_string(),
        });
    }
    let vals: Result<Vec<f32>, _> = parts.iter().map(|p| p.trim().parse::<f32>()).collect();
    let Ok(v) = vals else {
        return Err(TranslateError::InvalidQueryParam {
            name: "bbox",
            value: s.to_string(),
        });
    };
    if v.iter().any(|x| !x.is_finite()) || v[0] > v[2] || v[1] > v[3] {
        return Err(TranslateError::InvalidQueryParam {
            name: "bbox",
            value: s.to_string(),
        });
    }
    Ok(Some((v[0], v[1], v[2], v[3])))
}

fn err_response(err: TranslateError) -> Response<Body> {
    let status = match err {
        TranslateError::InvalidLayer(_)
        | TranslateError::CoordinatesOutOfBounds { .. }
        | TranslateError::TileOutOfBounds { .. }
        | TranslateError::InvalidQueryParam { .. } => StatusCode::BAD_REQUEST,
        TranslateError::YearNotFound { .. }
        | TranslateError::EntityNotFound { .. }
        | TranslateError::ArchiveNotFound(_)
        | TranslateError::CompareUnavailable => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": err.to_string() }))).into_response()
}

fn with_security_headers(mut resp: Response<Body>, content_type: &'static str) -> Response<Body> {
    let headers = resp.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP_HEADER),
    );
    resp
}

fn tile_meters_for(store: &WorldStore, slot: RunSlot) -> f32 {
    store
        .index(slot)
        .ok()
        .flatten()
        .map(|i| i.meta.tile_meters)
        .filter(|tm| tm.is_finite() && *tm > 0.0)
        .unwrap_or(DEFAULT_TILE_METERS)
}

pub fn build_router(store: Arc<WorldStore>) -> Router {
    build_router_with_config(store, ServerConfig::default())
}

pub fn build_router_with_config(store: Arc<WorldStore>, config: ServerConfig) -> Router {
    let state = AppState { store, config };
    Router::new()
        .route("/", get(index_html))
        .route("/assets/style.css", get(asset_css))
        .route("/assets/font5x7.js", get(asset_font_js))
        .route("/assets/sim90s.js", get(asset_sim90s_js))
        .route("/api/meta", get(api_meta))
        .route("/api/year/:year/raster/:layer", get(api_raster))
        .route("/api/year/:year/tiles/:layer/:z/:tx/:ty", get(api_xyz_tile))
        .route("/api/year/:year/agents.bin", get(api_agents_bin))
        .route("/api/year/:year/overlay", get(api_overlay))
        .route("/api/network/:year", get(api_network))
        .route("/api/culture/:year", get(api_culture))
        .route("/api/chronicle", get(api_chronicle))
        .route("/api/synopsis", get(api_synopsis))
        .route("/api/events", get(api_events))
        .route("/api/lab", get(api_lab))
        .route("/api/tile", get(api_tile))
        .route("/api/agent/:id", get(api_agent))
        .route("/api/community/:cid", get(api_community))
        .route("/api/assembly/:aid", get(api_assembly))
        .with_state(state)
}

pub async fn serve(store: Arc<WorldStore>, config: ServerConfig) -> Result<(), TranslateError> {
    if !config.bind.is_loopback() && !config.allow_non_loopback {
        return Err(TranslateError::Server(format!(
            "refusing to bind non-loopback address {} without allow_non_loopback=true",
            config.bind
        )));
    }
    let addr = SocketAddr::new(config.bind, config.port);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| TranslateError::Server(e.to_string()))?;
    let router = build_router_with_config(store, config);
    axum::serve(listener, router)
        .await
        .map_err(|e| TranslateError::Server(e.to_string()))
}

async fn index_html() -> Response<Body> {
    let page = maud::html! {
        (maud::DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                title { "auton viewer" }
                link rel="stylesheet" href="/assets/style.css";
            }
            body {
                canvas id="screen" {}
                input id="kbd-bridge" type="text" autocomplete="off" style="position:fixed;left:-9999px;top:0;width:1px;height:1px;opacity:0;" {}
                script src="/assets/font5x7.js" {}
                script src="/assets/sim90s.js" {}
            }
        }
    };
    with_security_headers(Html(page.into_string()).into_response(), "text/html; charset=utf-8")
}

async fn asset_css() -> Response<Body> {
    with_security_headers(STYLE_CSS.into_response(), "text/css; charset=utf-8")
}

async fn asset_font_js() -> Response<Body> {
    with_security_headers(FONT_JS.into_response(), "application/javascript; charset=utf-8")
}

async fn asset_sim90s_js() -> Response<Body> {
    with_security_headers(SIM90S_JS.into_response(), "application/javascript; charset=utf-8")
}

async fn api_meta(State(state): State<AppState>) -> Response<Body> {
    match state.store.primary() {
        Ok(idx) => {
            let latest = idx.latest_year().unwrap_or(0);
            let archive_name = state
                .store
                .archive_path(RunSlot::Primary)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "archive.sqlite".to_string());
            let has_compare = state.store.compare().ok().flatten().is_some();
            let repro = format_repro_command(&idx.meta, latest, &archive_name);
            let series: Vec<Value> = idx
                .years
                .iter()
                .filter_map(|&yr| idx.summaries.get(&yr))
                .map(|s| {
                    json!({
                        "year": s.year,
                        "tick": s.tick,
                        "population": s.population,
                        "total_births": s.total_births,
                        "total_deaths": s.total_deaths,
                        "live_assemblies": s.live_assemblies,
                        "mean_mass_kg": s.mean_body_mass_kg,
                        "mean_thermal_pref_c": s.mean_thermal_pref_c,
                        "mean_homeothermy": s.mean_homeothermy,
                        "mean_affiliation_polarity": s.mean_affiliation_polarity,
                        "max_temp_c": s.max_temp_c,
                        "peak_pathogen_load": s.peak_pathogen_load,
                        "dialect_divergence": s.mean_dialect_divergence,
                    })
                })
                .collect();
            Json(json!({
                "meta": idx.meta,
                "world_seed": idx.meta.world_seed,
                "width": idx.meta.grid_width,
                "height": idx.meta.grid_height,
                "has_compare": has_compare,
                "years": idx.years,
                "latest_year": latest,
                "repro_cmd": repro,
                "series": series,
            }))
            .into_response()
        }
        Err(e) => err_response(e),
    }
}

async fn api_raster(
    State(state): State<AppState>,
    Path((year, layer_str)): Path<(u32, String)>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let Some(layer) = RasterLayer::parse(&layer_str) else {
        return err_response(TranslateError::InvalidLayer(layer_str));
    };
    let slot = parse_slot(q.run.as_deref());
    let hyd = match state.store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    let tm = tile_meters_for(&state.store, slot);
    let out = render_raster_with_tile_meters(&hyd, layer, tm);
    let mut resp = with_security_headers(Response::new(Body::from(out.rgba)), "application/octet-stream");
    let headers = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&out.width.to_string()) {
        headers.insert("x-raster-width", v);
    }
    if let Ok(v) = HeaderValue::from_str(&out.height.to_string()) {
        headers.insert("x-raster-height", v);
    }
    if let Ok(v) = HeaderValue::from_str(&out.scale.to_string()) {
        headers.insert("x-raster-scale", v);
    }
    resp
}

async fn api_xyz_tile(
    State(state): State<AppState>,
    Path((year, layer_str, z, tx, ty)): Path<(u32, String, u8, u32, u32)>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let Some(layer) = RasterLayer::parse(&layer_str) else {
        return err_response(TranslateError::InvalidLayer(layer_str));
    };
    let max_z = state.config.max_xyz_zoom.min(state.store.max_tile_zoom());
    if z > max_z {
        return err_response(TranslateError::TileOutOfBounds { z, tx, ty });
    }
    let slot = parse_slot(q.run.as_deref());
    let key = (year, layer as u8, z, tx, ty);
    let tm = tile_meters_for(&state.store, slot);
    let bytes = match state.store.get_or_render_tile(slot, key, || {
        let hyd = state.store.get_year(slot, year)?;
        let out = render_xyz_tile_with_tile_meters(&hyd, layer, z, tx, ty, tm)?;
        Ok(out.rgba)
    }) {
        Ok(b) => b,
        Err(e) => return err_response(e),
    };
    with_security_headers(Response::new(Body::from(bytes)), "application/octet-stream")
}

async fn api_agents_bin(
    State(state): State<AppState>,
    Path(year): Path<u32>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let bbox = match parse_bbox(q.bbox.as_deref()) {
        Ok(b) => b,
        Err(e) => return err_response(e),
    };
    let slot = parse_slot(q.run.as_deref());
    let hyd = match state.store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    let bytes = encode_agents_bin(&hyd.agents, bbox, state.config.max_agents_bin);
    with_security_headers(Response::new(Body::from(bytes)), "application/octet-stream")
}

async fn api_overlay(
    State(state): State<AppState>,
    Path(year): Path<u32>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let tm = tile_meters_for(&state.store, slot);
    match state.store.get_year(slot, year) {
        Ok(hyd) => {
            let mut agent_pos: BTreeMap<u64, (f32, f32, Option<&str>)> = BTreeMap::new();
            let mut social_pt: BTreeMap<&str, (f32, f32, &str)> = BTreeMap::new();
            for c in &hyd.communities {
                if c.layer == CommunityLayer::Social {
                    let col = cluster_color(&c.id).1;
                    social_pt.insert(c.id.as_str(), (c.core_point.0, c.core_point.1, col));
                }
            }

            let agents_json: Vec<Value> = hyd
                .agents
                .iter()
                .map(|a| {
                    let social_id = a.community_ids.iter().find(|id| id.starts_with("C-S")).map(String::as_str);
                    let dialect_id = a.community_ids.iter().find(|id| id.starts_with("C-D")).map(String::as_str);
                    agent_pos.insert(a.id, (f32::from(a.x), f32::from(a.y), social_id));
                    json!({
                        "id": a.id,
                        "x": a.x,
                        "y": a.y,
                        "endo": a.homeothermy,
                        "loco": (a.loco_mode as u8).min(2),
                        "social_id": social_id,
                        "dialect_id": dialect_id,
                        "body_mass_kg": a.body_mass_kg,
                        "homeothermy": a.homeothermy,
                        "community_ids": a.community_ids,
                    })
                })
                .collect();

            let assemblies_json: Vec<Value> = hyd
                .assemblies
                .iter()
                .map(|a| {
                    json!({
                        "id": a.id,
                        "x": a.x_m / tm,
                        "y": a.y_m / tm,
                        "nodes": a.node_count,
                        "hollow": a.has_hollow,
                        "x_m": a.x_m,
                        "y_m": a.y_m,
                        "z_m": a.z_m,
                        "node_count": a.node_count,
                        "total_mass_kg": a.total_mass_kg,
                        "max_temp_c": a.max_temp_c,
                        "has_hollow": a.has_hollow,
                        "has_fluid": a.has_fluid,
                    })
                })
                .collect();

            let communities_json: Vec<Value> = hyd
                .communities
                .iter()
                .map(|c| {
                    let hull: Vec<[f32; 2]> = c.hull.iter().map(|&(hx, hy)| [hx, hy]).collect();
                    json!({
                        "id": c.id,
                        "layer": c.layer.key(),
                        "year": c.year,
                        "member_count": c.members.len(),
                        "color_hex": cluster_color(&c.id).1,
                        "centroid": [c.centroid.0, c.centroid.1],
                        "core_point": [c.core_point.0, c.core_point.1],
                        "hull": hull,
                        "members": c.members,
                    })
                })
                .collect();

            let mut social_links: Vec<Value> = Vec::new();
            let mut bridge_counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
            for &(u, v, val) in &hyd.tom_edges {
                if val <= 0.05 || u == v {
                    continue;
                }
                let (Some(&(x1, y1, su)), Some(&(x2, y2, sv))) = (agent_pos.get(&u), agent_pos.get(&v)) else {
                    continue;
                };
                match (su, sv) {
                    (Some(fu), Some(fv)) if fu == fv => {
                        if social_links.len() < MAX_OVERLAY_LINKS {
                            let dx = x2 - x1;
                            let dy = y2 - y1;
                            if dx * dx + dy * dy <= 28.0 * 28.0 {
                                social_links.push(json!({
                                    "faction_id": fu,
                                    "x1": x1,
                                    "y1": y1,
                                    "x2": x2,
                                    "y2": y2,
                                    "color_hex": cluster_color(fu).1,
                                }));
                            }
                        }
                    }
                    (Some(fu), Some(fv)) => {
                        let key = if fu <= fv { (fu, fv) } else { (fv, fu) };
                        *bridge_counts.entry(key).or_insert(0) += 1;
                    }
                    _ => {}
                }
            }

            let mut bridge_vec: Vec<((&str, &str), usize)> = bridge_counts.into_iter().collect();
            bridge_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            bridge_vec.truncate(MAX_OVERLAY_BRIDGES);
            let social_bridges: Vec<Value> = bridge_vec
                .into_iter()
                .filter_map(|((fu, fv), count)| {
                    let &(x1, y1, col) = social_pt.get(fu)?;
                    let &(x2, y2, _) = social_pt.get(fv)?;
                    Some(json!({
                        "from_id": fu,
                        "to_id": fv,
                        "count": count,
                        "x1": x1,
                        "y1": y1,
                        "x2": x2,
                        "y2": y2,
                        "color_hex": col,
                    }))
                })
                .collect();

            Json(json!({
                "year": hyd.year,
                "agents": agents_json,
                "assemblies": assemblies_json,
                "communities": communities_json,
                "social_links": social_links,
                "social_bridges": social_bridges,
            }))
            .into_response()
        }
        Err(e) => err_response(e),
    }
}

async fn api_network(
    State(state): State<AppState>,
    Path(year): Path<u32>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match state.store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    match state.store.get_year(slot, year) {
        Ok(hyd) => Json(build_agent_network(&idx, &hyd, year)).into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_culture(
    State(state): State<AppState>,
    Path(year): Path<u32>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    match state.store.get_year(slot, year) {
        Ok(hyd) => Json(build_culture_network(&hyd, year)).into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_chronicle(State(state): State<AppState>) -> Response<Body> {
    match state.store.primary() {
        Ok(idx) => Json(synthesize_chronicle(&idx)).into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_synopsis(State(state): State<AppState>) -> Response<Body> {
    match synthesize_world_story(&state.store) {
        Ok(syn) => Json(syn).into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_events(State(state): State<AppState>) -> Response<Body> {
    let (latest_year, refreshed) = match state.store.refresh(RunSlot::Primary) {
        Ok(v) => v,
        Err(e) => return err_response(e),
    };
    let years = state.store.primary().map(|i| i.years).unwrap_or_default();
    Json(json!({
        "refreshed": refreshed,
        "latest_year": latest_year,
        "years": years,
    }))
    .into_response()
}

async fn api_lab(State(state): State<AppState>) -> Response<Body> {
    let primary = match state.store.primary() {
        Ok(i) => i,
        Err(e) => return err_response(e),
    };
    let latest_p = primary.latest_year().unwrap_or(0);
    let primary_path = state
        .store
        .archive_path(RunSlot::Primary)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "archive.sqlite".to_string());
    let repro_cmd_primary = format_repro_command(&primary.meta, latest_p, &primary_path);

    let compare_idx = state.store.compare().ok().flatten();
    let has_compare = compare_idx.is_some();
    let compare_path = state
        .store
        .archive_path(RunSlot::Compare)
        .map(|p| p.display().to_string());
    let repro_cmd_compare = compare_idx.as_ref().zip(compare_path.as_deref()).map(|(c, cp)| {
        format_repro_command(&c.meta, c.latest_year().unwrap_or(0), cp)
    });
    let compare = compare_idx.map(|c| {
        let mut payload = build_comparison(&primary, &c);
        payload.repro_cmd_primary = repro_cmd_primary.clone();
        if let Some(ref rc) = repro_cmd_compare {
            payload.repro_cmd_compare = rc.clone();
        }
        payload
    });

    Json(json!({
        "has_compare": has_compare,
        "repro_cmd": repro_cmd_primary,
        "repro_cmd_primary": repro_cmd_primary,
        "repro_cmd_compare": repro_cmd_compare,
        "compare": compare,
    }))
    .into_response()
}

fn inspector_text(narrative: String, field_journal: String, raw_evidence: String) -> Value {
    json!({
        "narrative": narrative,
        "field_journal": field_journal,
        "raw_evidence": raw_evidence,
    })
}

async fn api_tile(
    State(state): State<AppState>,
    Query(q): Query<TileQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match state.store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    let year = q.year.unwrap_or_else(|| idx.latest_year().unwrap_or(0));
    let x = q.x.unwrap_or(0);
    let y = q.y.unwrap_or(0);
    if u32::from(x) >= idx.meta.grid_width || u32::from(y) >= idx.meta.grid_height {
        return err_response(TranslateError::CoordinatesOutOfBounds {
            x,
            y,
            width: idx.meta.grid_width,
            height: idx.meta.grid_height,
        });
    }
    let hyd = match state.store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };

    let sample = hyd.tile_grid.as_ref().and_then(|tg| {
        let sx = (u32::from(x) / tg.scale.max(1)).min(tg.width.saturating_sub(1));
        let sy = (u32::from(y) / tg.scale.max(1)).min(tg.height.saturating_sub(1));
        tg.samples.get((sy * tg.width + sx) as usize)
    });

    let (narrative, field_journal, raw_evidence, stats, items) = match sample {
        Some(s) => {
            let biome = biome_name(s.biome_id);
            (
                format!(
                    "Tile ({x}, {y}) in year {year} is {biome} at {:.1} m elevation, {:.1} C ambient temperature, and {:.0} kcal flora.",
                    s.elev_m, s.temp_c, s.flora_kcal
                ),
                format!(
                    "Y{year} ({x},{y}) {biome} elev={:.1}m water={:.2}m temp={:.1}C flora={:.0} path={:.2} comp={:.2} scent={:.2}",
                    s.elev_m, s.water_m, s.temp_c, s.flora_kcal, s.pathogen, s.compaction, s.scent
                ),
                format!(
                    "tile x={x} y={y} year={year} biome_id={} biome={biome} elev_m={:.3} water_m={:.3} temp_c={:.3} flora_kcal={:.2} pathogen={:.4} compaction={:.4} scent={:.4} mark={}",
                    s.biome_id, s.elev_m, s.water_m, s.temp_c, s.flora_kcal, s.pathogen, s.compaction, s.scent, s.has_mark
                ),
                vec![
                    ["BIOME", biome].map(String::from),
                    ["ELEV".to_string(), format!("{:.1} m", s.elev_m)],
                    ["TEMP".to_string(), format!("{:.1} C", s.temp_c)],
                    ["WATER".to_string(), format!("{:.2} m", s.water_m)],
                    ["FLORA".to_string(), format!("{:.0} kcal", s.flora_kcal)],
                    ["PATHOGEN".to_string(), format!("{:.2}", s.pathogen)],
                    ["COMPACT".to_string(), format!("{:.2}", s.compaction)],
                    ["SCENT".to_string(), format!("{:.2}", s.scent)],
                ],
                vec![format!("biome={biome} mark={}", if s.has_mark { "yes" } else { "no" })],
            )
        }
        None => (
            format!("Tile ({x}, {y}) in year {year} has no raster sample available."),
            format!("Y{year} ({x},{y}) no tile_grid sample"),
            format!("tile x={x} y={y} year={year} sample=none"),
            vec![["POS".to_string(), format!("({x}, {y})")]],
            Vec::new(),
        ),
    };

    Json(json!({
        "kind": "tile",
        "year": year,
        "x": x,
        "y": y,
        "title": format!("TILE ({x}, {y})"),
        "subtitle": format!("YEAR {year}"),
        "text": inspector_text(narrative, field_journal, raw_evidence),
        "stats": stats,
        "items": items,
        "links": [],
        "path": [],
        "glyphs": [],
        "blueprint_nodes": [],
        "blueprint_joints": [],
    }))
    .into_response()
}

async fn api_agent(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Query(q): Query<TileQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match state.store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    let year = q.year.unwrap_or_else(|| idx.latest_year().unwrap_or(0));
    let hyd = match state.store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    let Some(a) = hyd.agents.iter().find(|a| a.id == id) else {
        return err_response(TranslateError::EntityNotFound {
            kind: "agent",
            id: id.to_string(),
            year,
        });
    };
    let handle = format_agent_handle(a.id);
    let path = state.store.agent_path(slot, id, year);
    let narrative = format!(
        "{handle} was observed at ({}, {}) in year {year} weighing {:.1} kg with {:.2} homeothermy and {} locomotion.",
        a.x, a.y, a.body_mass_kg, a.homeothermy, a.loco_mode.as_str()
    );
    let field_journal = format!(
        "{handle} Y{year} ({},{}) mass={:.1}kg homeo={:.2} aff={:.2} energy={:.2} hydro={:.2} integ={:.2}",
        a.x, a.y, a.body_mass_kg, a.homeothermy, a.affiliation_polarity, a.energy_frac, a.hydration, a.tissue_integrity
    );
    let raw_evidence = format!(
        "id={} year={year} x={} y={} z={:.2} age={} repro={} loco={} sig={}",
        a.id, a.x, a.y, a.z, a.age_ticks, a.repro_mode.as_str(), a.loco_mode.as_str(), a.signal_channel.as_str()
    );
    let stats = vec![
        ["POS".to_string(), format!("({}, {})", a.x, a.y)],
        ["MASS".to_string(), format!("{:.1} kg", a.body_mass_kg)],
        ["HOMEO".to_string(), format!("{:.2}", a.homeothermy)],
        ["TPREF".to_string(), format!("{:.1} C", a.thermal_pref_c)],
        ["REPRO".to_string(), a.repro_mode.as_str().to_string()],
        ["LOCO".to_string(), a.loco_mode.as_str().to_string()],
        ["ENERGY".to_string(), format!("{:.2}", a.energy_frac)],
        ["HYDRO".to_string(), format!("{:.2}", a.hydration)],
    ];
    let mut links: Vec<Value> = a
        .community_ids
        .iter()
        .map(|cid| json!({ "kind": "community", "target": cid, "label": cid }))
        .collect();
    if let Some(pa) = a.parent_a {
        links.push(json!({ "kind": "agent", "target": pa.to_string(), "label": format!("PA {}", format_agent_handle(pa)) }));
    }
    if let Some(pb) = a.parent_b {
        links.push(json!({ "kind": "agent", "target": pb.to_string(), "label": format!("PB {}", format_agent_handle(pb)) }));
    }
    let glyphs: Vec<Value> = hyd
        .lex_sets
        .get(&a.id)
        .map(|set| {
            set.iter()
                .take(12)
                .map(|&bits| {
                    let bits_hex = format!("{bits:016X}");
                    json!({
                        "bits": bits,
                        "bits_hex": bits_hex,
                        "hex": format_symbol_hex(bits),
                        "rule": format!("signal motif {bits_hex}"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Json(json!({
        "kind": "agent",
        "year": year,
        "agent": a,
        "title": handle,
        "subtitle": format!("ORGANISM · YEAR {year}"),
        "text": inspector_text(narrative, field_journal, raw_evidence),
        "stats": stats,
        "items": [],
        "links": links,
        "path": path,
        "glyphs": glyphs,
        "blueprint_nodes": [],
        "blueprint_joints": [],
    }))
    .into_response()
}

async fn api_community(
    State(state): State<AppState>,
    Path(cid): Path<String>,
    Query(q): Query<TileQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match state.store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    let year = q.year.unwrap_or_else(|| idx.latest_year().unwrap_or(0));
    let hyd = match state.store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    let Some(c) = hyd.communities.iter().find(|c| c.id == cid) else {
        return err_response(TranslateError::EntityNotFound {
            kind: "community",
            id: cid,
            year,
        });
    };
    let tb = translate_community(c, &[(year, c.centroid.0, c.centroid.1, c.members.len())]);
    let stats = vec![
        ["LAYER".to_string(), c.layer.key().to_string()],
        ["MEMBERS".to_string(), c.members.len().to_string()],
        ["MASS".to_string(), format!("{:.1} kg", c.mean_mass_kg)],
        ["HOMEO".to_string(), format!("{:.2}", c.mean_homeothermy)],
        ["AFFIL".to_string(), format!("{:.2}", c.mean_affiliation)],
        ["CENTER".to_string(), format!("({:.1},{:.1})", c.centroid.0, c.centroid.1)],
    ];
    let links: Vec<Value> = c
        .members
        .iter()
        .take(16)
        .map(|&mid| {
            json!({
                "kind": "agent",
                "target": mid.to_string(),
                "label": format_agent_handle(mid),
            })
        })
        .collect();
    let items: Vec<String> = if c.parent_ids.is_empty() {
        Vec::new()
    } else {
        vec![format!("parents: {}", c.parent_ids.join(", "))]
    };

    Json(json!({
        "kind": "community",
        "year": year,
        "community": c,
        "title": c.id,
        "subtitle": format!("{} · YEAR {year}", c.layer.label().to_uppercase()),
        "text": inspector_text(tb.narrative, tb.field_journal, tb.raw_evidence),
        "stats": stats,
        "items": items,
        "links": links,
        "path": [[year, c.centroid.0, c.centroid.1]],
        "glyphs": [],
        "blueprint_nodes": [],
        "blueprint_joints": [],
    }))
    .into_response()
}

async fn api_assembly(
    State(state): State<AppState>,
    Path(aid): Path<u64>,
    Query(q): Query<TileQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match state.store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    let year = q.year.unwrap_or_else(|| idx.latest_year().unwrap_or(0));
    let tm = tile_meters_for(&state.store, slot);
    let hyd = match state.store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    let Some(a) = hyd.assemblies.iter().find(|a| a.id == aid) else {
        return err_response(TranslateError::EntityNotFound {
            kind: "assembly",
            id: aid.to_string(),
            year,
        });
    };
    let tx = a.x_m / tm;
    let ty = a.y_m / tm;
    let narrative = format!(
        "Assembly #{} sits at tile ({tx:.1}, {ty:.1}) with {} nodes, {:.1} kg total mass, and peak temperature {:.1} C.",
        a.id, a.node_count, a.total_mass_kg, a.max_temp_c
    );
    let field_journal = format!(
        "ASM-{} Y{year} ({tx:.1},{ty:.1}) n={} mass={:.1}kg maxT={:.1}C emf={:.2}V I={:.2}A",
        a.id, a.node_count, a.total_mass_kg, a.max_temp_c, a.open_circuit_emf_v, a.circuit_current_a
    );
    let raw_evidence = format!(
        "id={} year={year} x_m={:.2} y_m={:.2} z_m={:.2} nodes={} hollow={} fluid={} loop={} axle={}",
        a.id, a.x_m, a.y_m, a.z_m, a.node_count, a.has_hollow, a.has_fluid, a.has_conductive_loop, a.has_axle
    );
    let stats = vec![
        ["NODES".to_string(), a.node_count.to_string()],
        ["MASS".to_string(), format!("{:.1} kg", a.total_mass_kg)],
        ["MAX T".to_string(), format!("{:.1} C", a.max_temp_c)],
        ["EMF".to_string(), format!("{:.2} V", a.open_circuit_emf_v)],
        ["CURRENT".to_string(), format!("{:.2} A", a.circuit_current_a)],
        ["HOLLOW".to_string(), if a.has_hollow { "yes" } else { "no" }.to_string()],
        ["FLUID".to_string(), if a.has_fluid { "yes" } else { "no" }.to_string()],
        ["AXLE".to_string(), if a.has_axle { "yes" } else { "no" }.to_string()],
    ];

    Json(json!({
        "kind": "assembly",
        "year": year,
        "assembly": a,
        "title": format!("ASSEMBLY #{}", a.id),
        "subtitle": format!("PHYSICAL STRUCTURE · YEAR {year}"),
        "text": inspector_text(narrative, field_journal, raw_evidence),
        "stats": stats,
        "items": [],
        "links": [],
        "path": [[year, tx, ty]],
        "glyphs": [],
        "blueprint_nodes": [],
        "blueprint_joints": [],
    }))
    .into_response()
}
