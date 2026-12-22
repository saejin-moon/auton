//! localhost-only read-only axum http server

use crate::TranslateError;
use crate::compare::{build_comparison, format_repro_command};
use crate::graphs::{build_agent_network, build_culture_network};
use crate::raster::{
    MAX_AGENTS_BIN_RECORDS, MAX_XYZ_ZOOM, RasterLayer, encode_agents_bin, render_raster,
    render_xyz_tile,
};
use crate::store::{RunSlot, WorldStore};
use crate::synopsis::synthesize_world_story;
use crate::translate::synthesize_chronicle;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, Response, StatusCode, header};
use axum::response::{Html, IntoResponse, Json};
use axum::routing::get;
use serde::Deserialize;
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

const STYLE_CSS: &str = include_str!("../assets/style.css");
const FONT_JS: &str = include_str!("../assets/font5x7.js");
const SIM90S_JS: &str = include_str!("../assets/sim90s.js");

const CSP_HEADER: &str = "default-src 'self' 'unsafe-inline' data:";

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

pub fn build_router(store: Arc<WorldStore>) -> Router {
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
        .with_state(store)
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
    let router = build_router(store);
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

async fn api_meta(State(store): State<Arc<WorldStore>>) -> Response<Body> {
    match store.primary() {
        Ok(idx) => {
            let latest = idx.latest_year().unwrap_or(0);
            let archive_name = store
                .archive_path(RunSlot::Primary)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "archive.sqlite".to_string());
            let has_compare = store.compare().ok().flatten().is_some();
            let repro = format_repro_command(&idx.meta, latest, &archive_name);
            Json(json!({
                "meta": idx.meta,
                "width": idx.meta.grid_width,
                "height": idx.meta.grid_height,
                "has_compare": has_compare,
                "years": idx.years,
                "latest_year": latest,
                "repro_cmd": repro,
            }))
            .into_response()
        }
        Err(e) => err_response(e),
    }
}

async fn api_raster(
    State(store): State<Arc<WorldStore>>,
    Path((year, layer_str)): Path<(u32, String)>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let Some(layer) = RasterLayer::parse(&layer_str) else {
        return err_response(TranslateError::InvalidLayer(layer_str));
    };
    let slot = parse_slot(q.run.as_deref());
    let hyd = match store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    let out = render_raster(&hyd, layer);
    let mut resp = Response::new(Body::from(out.rgba));
    let headers = resp.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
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
    State(store): State<Arc<WorldStore>>,
    Path((year, layer_str, z, tx, ty)): Path<(u32, String, u8, u32, u32)>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let Some(layer) = RasterLayer::parse(&layer_str) else {
        return err_response(TranslateError::InvalidLayer(layer_str));
    };
    let slot = parse_slot(q.run.as_deref());
    let key = (year, layer as u8, z, tx, ty);
    let bytes = match store.get_or_render_tile(slot, key, || {
        let hyd = store.get_year(slot, year)?;
        let out = render_xyz_tile(&hyd, layer, z, tx, ty)?;
        Ok(out.rgba)
    }) {
        Ok(b) => b,
        Err(e) => return err_response(e),
    };
    with_security_headers(Response::new(Body::from(bytes)), "application/octet-stream")
}

async fn api_agents_bin(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let bbox = match parse_bbox(q.bbox.as_deref()) {
        Ok(b) => b,
        Err(e) => return err_response(e),
    };
    let slot = parse_slot(q.run.as_deref());
    let hyd = match store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    let bytes = encode_agents_bin(&hyd.agents, bbox, MAX_AGENTS_BIN_RECORDS);
    with_security_headers(Response::new(Body::from(bytes)), "application/octet-stream")
}

async fn api_overlay(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    match store.get_year(slot, year) {
        Ok(hyd) => Json(json!({
            "year": hyd.year,
            "agents": hyd.agents,
            "assemblies": hyd.assemblies,
            "communities": hyd.communities,
            "social_links": hyd.tom_edges,
            "social_bridges": [],
        }))
        .into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_network(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    match store.get_year(slot, year) {
        Ok(hyd) => Json(build_agent_network(&idx, &hyd, year)).into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_culture(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<RunQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    match store.get_year(slot, year) {
        Ok(hyd) => Json(build_culture_network(&hyd, year)).into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_chronicle(State(store): State<Arc<WorldStore>>) -> Response<Body> {
    match store.primary() {
        Ok(idx) => Json(synthesize_chronicle(&idx)).into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_synopsis(State(store): State<Arc<WorldStore>>) -> Response<Body> {
    match synthesize_world_story(&store) {
        Ok(syn) => Json(syn).into_response(),
        Err(e) => err_response(e),
    }
}

async fn api_events(State(store): State<Arc<WorldStore>>) -> Response<Body> {
    let (latest_year, refreshed) = match store.refresh(RunSlot::Primary) {
        Ok(v) => v,
        Err(e) => return err_response(e),
    };
    let years = store.primary().map(|i| i.years).unwrap_or_default();
    Json(json!({
        "refreshed": refreshed,
        "latest_year": latest_year,
        "years": years,
    }))
    .into_response()
}

async fn api_lab(State(store): State<Arc<WorldStore>>) -> Response<Body> {
    let primary = match store.primary() {
        Ok(i) => i,
        Err(e) => return err_response(e),
    };
    let latest = primary.latest_year().unwrap_or(0);
    let archive_name = store
        .archive_path(RunSlot::Primary)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "primary.sqlite".to_string());
    let repro_cmd = format_repro_command(&primary.meta, latest, &archive_name);
    let compare = store
        .compare()
        .ok()
        .flatten()
        .map(|c| build_comparison(&primary, &c));
    Json(json!({
        "repro_cmd": repro_cmd,
        "compare": compare,
    }))
    .into_response()
}

async fn api_tile(
    State(store): State<Arc<WorldStore>>,
    Query(q): Query<TileQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match store.index(slot) {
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
    Json(json!({
        "kind": "tile",
        "year": year,
        "x": x,
        "y": y,
    }))
    .into_response()
}

async fn api_agent(
    State(store): State<Arc<WorldStore>>,
    Path(id): Path<u64>,
    Query(q): Query<TileQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    let year = q.year.unwrap_or_else(|| idx.latest_year().unwrap_or(0));
    let hyd = match store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    match hyd.agents.iter().find(|a| a.id == id) {
        Some(a) => Json(json!({
            "kind": "agent",
            "year": year,
            "agent": a,
            "path": store.agent_path(slot, id, year),
        }))
        .into_response(),
        None => err_response(TranslateError::EntityNotFound {
            kind: "agent",
            id: id.to_string(),
            year,
        }),
    }
}

async fn api_community(
    State(store): State<Arc<WorldStore>>,
    Path(cid): Path<String>,
    Query(q): Query<TileQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    let year = q.year.unwrap_or_else(|| idx.latest_year().unwrap_or(0));
    let hyd = match store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    match hyd.communities.iter().find(|c| c.id == cid) {
        Some(c) => Json(json!({
            "kind": "community",
            "year": year,
            "community": c,
        }))
        .into_response(),
        None => err_response(TranslateError::EntityNotFound {
            kind: "community",
            id: cid,
            year,
        }),
    }
}

async fn api_assembly(
    State(store): State<Arc<WorldStore>>,
    Path(aid): Path<u64>,
    Query(q): Query<TileQuery>,
) -> Response<Body> {
    let slot = parse_slot(q.run.as_deref());
    let idx = match store.index(slot) {
        Ok(Some(i)) => i,
        Ok(None) => return err_response(TranslateError::CompareUnavailable),
        Err(e) => return err_response(e),
    };
    let year = q.year.unwrap_or_else(|| idx.latest_year().unwrap_or(0));
    let hyd = match store.get_year(slot, year) {
        Ok(h) => h,
        Err(e) => return err_response(e),
    };
    match hyd.assemblies.iter().find(|a| a.id == aid) {
        Some(a) => Json(json!({
            "kind": "assembly",
            "year": year,
            "assembly": a,
        }))
        .into_response(),
        None => err_response(TranslateError::EntityNotFound {
            kind: "assembly",
            id: aid.to_string(),
            year,
        }),
    }
}
