//! Localhost-only `axum` HTTP server wiring server-rendered `maud` views, inspector partials,
//! binary RGBA rasters, and interactive canvas/graph overlays.

use crate::compare::build_comparison;
use crate::graphs::{build_agent_network, build_culture_network};
use crate::index::RunIndex;
use crate::raster::{RasterLayer, render_raster};
use crate::store::{RunSlot, WorldStore};
use crate::translate::{TranslationMode, synthesize_chronicle};
use crate::views;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use unosim_ca::CHUNK_DIM;

const STYLE_CSS: &str = include_str!("../assets/style.css");
const APP_JS: &str = include_str!("../assets/app.js");

#[derive(Debug, Deserialize, Default)]
struct PageQuery {
    year: Option<u32>,
    mode: Option<String>,
    category: Option<String>,
    entity: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TileQuery {
    year: u32,
    x: u16,
    y: u16,
    mode: Option<String>,
    run: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct EntityQuery {
    year: Option<u32>,
    mode: Option<String>,
    run: Option<String>,
}

fn parse_run(s: Option<&str>) -> RunSlot {
    match s {
        Some("compare") => RunSlot::Compare,
        _ => RunSlot::Primary,
    }
}

fn resolve_year(index: &RunIndex, requested: Option<u32>) -> u32 {
    match requested {
        Some(y) if index.years.contains(&y) => y,
        _ => index.latest_year(),
    }
}

fn resolve_optional_year(index: &RunIndex, requested: Option<u32>) -> Result<u32, StatusCode> {
    match requested {
        None => Ok(index.latest_year()),
        Some(y) if index.years.contains(&y) => Ok(y),
        Some(_) => Err(StatusCode::NOT_FOUND),
    }
}

async fn css_handler() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        STYLE_CSS,
    )
}

async fn js_handler() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
        APP_JS,
    )
}

async fn map_page(State(store): State<Arc<WorldStore>>, Query(q): Query<PageQuery>) -> Response {
    let idx = store.primary();
    let yr = resolve_year(idx, q.year);
    let mode = TranslationMode::parse(q.mode.as_deref());
    views::map_tab(idx, yr, mode, store.compare().is_some()).into_response()
}

async fn chronicle_page(State(store): State<Arc<WorldStore>>, Query(q): Query<PageQuery>) -> Response {
    let idx = store.primary();
    let yr = resolve_year(idx, q.year);
    let mode = TranslationMode::parse(q.mode.as_deref());
    let entries = synthesize_chronicle(idx);
    views::chronicle_tab(
        idx,
        yr,
        mode,
        store.compare().is_some(),
        &entries,
        q.category.as_deref(),
        q.entity.as_deref(),
    )
    .into_response()
}

async fn network_page(State(store): State<Arc<WorldStore>>, Query(q): Query<PageQuery>) -> Response {
    let idx = store.primary();
    let yr = resolve_year(idx, q.year);
    let mode = TranslationMode::parse(q.mode.as_deref());
    let Ok(hyd) = store.get_year(RunSlot::Primary, yr) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let net = build_agent_network(idx, &hyd, yr);
    views::network_tab(idx, yr, mode, store.compare().is_some(), &net).into_response()
}

async fn culture_page(State(store): State<Arc<WorldStore>>, Query(q): Query<PageQuery>) -> Response {
    let idx = store.primary();
    let yr = resolve_year(idx, q.year);
    let mode = TranslationMode::parse(q.mode.as_deref());
    let Ok(hyd) = store.get_year(RunSlot::Primary, yr) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cult = build_culture_network(idx, &hyd, yr);
    views::culture_tab(idx, yr, mode, store.compare().is_some(), &cult).into_response()
}

async fn lab_page(State(store): State<Arc<WorldStore>>, Query(q): Query<PageQuery>) -> Response {
    let idx = store.primary();
    let cmp = store.compare().map(|c| build_comparison(idx, c));
    let yr = match q.year {
        Some(y) => resolve_year(idx, Some(y)),
        None => cmp
            .as_ref()
            .and_then(|c| c.aligned_years.last().copied())
            .unwrap_or_else(|| idx.latest_year()),
    };
    let mode = TranslationMode::parse(q.mode.as_deref());
    views::lab_tab(idx, yr, mode, cmp.as_ref()).into_response()
}

async fn partial_tile(State(store): State<Arc<WorldStore>>, Query(q): Query<TileQuery>) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if (q.x as u32) >= idx.meta.grid_width || (q.y as u32) >= idx.meta.grid_height {
        return (StatusCode::BAD_REQUEST, "tile coordinates out of bounds").into_response();
    }
    let Ok(hyd) = store.get_year(slot, q.year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let w = hyd.width as usize;
    let base = &hyd.base[(q.y as usize) * w + (q.x as usize)];
    let dt = RunIndex::dynamic_tile(&hyd.dynamic.active_chunks, hyd.width, q.x, q.y);
    let chunks_x = w / CHUNK_DIM;
    let c_idx = ((q.y as usize) / CHUNK_DIM) * chunks_x + ((q.x as usize) / CHUNK_DIM);
    let mark_count = hyd
        .dynamic
        .active_chunks
        .get(c_idx)
        .and_then(|o| o.as_ref())
        .map(|ch| ch.marks.iter().filter(|m| m.x == q.x && m.y == q.y).count())
        .unwrap_or(0);
    let item_count = hyd
        .dynamic
        .chunks
        .get(c_idx)
        .map(|ch| ch.ground_items.iter().filter(|it| it.x == q.x && it.y == q.y).count())
        .unwrap_or(0);
    let mode = TranslationMode::parse(q.mode.as_deref());
    views::tile_partial(q.x, q.y, base, dt, mark_count, item_count, mode).into_response()
}

async fn partial_agent(
    State(store): State<Arc<WorldStore>>,
    Path(agent_id): Path<u64>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(yr) = resolve_optional_year(idx, q.year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, yr) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mode = TranslationMode::parse(q.mode.as_deref());
    for ch in &hyd.dynamic.chunks {
        for (i, h) in ch.hot.iter().enumerate() {
            if h.alive && h.id.as_u64() == agent_id {
                let path = idx.agent_paths.get(&agent_id).map(|v| v.as_slice()).unwrap_or(&[]);
                let comms = idx
                    .year_agents
                    .get(&yr)
                    .and_then(|v| v.iter().find(|a| a.id == agent_id))
                    .map(|a| a.community_ids.as_slice())
                    .unwrap_or(&[]);
                return views::agent_partial(
                    yr,
                    h,
                    &ch.cold[i],
                    ch.held_matter[i].as_ref(),
                    path,
                    comms,
                    mode,
                )
                .into_response();
            }
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn partial_community(
    State(store): State<Arc<WorldStore>>,
    Path(cid): Path<String>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(yr) = resolve_optional_year(idx, q.year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mode = TranslationMode::parse(q.mode.as_deref());
    let Some(cluster) = idx
        .communities
        .get(&yr)
        .and_then(|list| list.iter().find(|c| c.id == cid))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let path = idx
        .community_paths
        .get(&cid)
        .map(|v| v.as_slice())
        .unwrap_or(&[]);
    views::community_partial(cluster, path, mode).into_response()
}

async fn partial_assembly(
    State(store): State<Arc<WorldStore>>,
    Path(aid): Path<u64>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(yr) = resolve_optional_year(idx, q.year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, yr) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mode = TranslationMode::parse(q.mode.as_deref());
    for (id, asm) in hyd.dynamic.assemblies.iter() {
        if id.as_u64() == aid {
            return views::assembly_partial(asm, mode).into_response();
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

#[derive(Serialize)]
struct MetaResponse {
    width: u32,
    height: u32,
    tile_meters: f32,
    years: Vec<u32>,
    has_compare: bool,
    has_exact_lineage: bool,
    has_localized_peaks: bool,
}

async fn api_meta(State(store): State<Arc<WorldStore>>) -> impl IntoResponse {
    let idx = store.primary();
    Json(MetaResponse {
        width: idx.meta.grid_width,
        height: idx.meta.grid_height,
        tile_meters: idx.meta.tile_meters,
        years: idx.years.clone(),
        has_compare: store.compare().is_some(),
        has_exact_lineage: idx.has_exact_lineage,
        has_localized_peaks: idx.has_localized_peaks,
    })
}

async fn api_raster(
    State(store): State<Arc<WorldStore>>,
    Path((year, layer_name)): Path<(u32, String)>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let Some(layer) = RasterLayer::parse(&layer_name) else {
        return (StatusCode::BAD_REQUEST, "unknown raster layer").into_response();
    };
    let slot = parse_run(q.run.as_deref());
    let Ok(hyd) = store.get_year(slot, year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let r = render_raster(&hyd, layer);
    let mut resp = r.rgba.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    h.insert("X-Raster-Width", HeaderValue::from_str(&r.width.to_string()).unwrap());
    h.insert("X-Raster-Height", HeaderValue::from_str(&r.height.to_string()).unwrap());
    h.insert("X-Raster-Scale", HeaderValue::from_str(&r.scale.to_string()).unwrap());
    resp
}

#[derive(Serialize)]
struct OverlayAgent {
    id: u64,
    x: u16,
    y: u16,
    endo: f32,
}

#[derive(Serialize)]
struct OverlayAssembly {
    id: u64,
    x: f32,
    y: f32,
    nodes: usize,
}

#[derive(Serialize)]
struct OverlayCommunity<'a> {
    id: &'a str,
    layer: &'static str,
    member_count: usize,
    centroid: (f32, f32),
    hull: &'a [(f32, f32)],
}

#[derive(Serialize)]
struct OverlayResponse<'a> {
    year: u32,
    agents: Vec<OverlayAgent>,
    assemblies: Vec<OverlayAssembly>,
    communities: Vec<OverlayCommunity<'a>>,
}

async fn api_overlay(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !idx.years.contains(&year) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let tm = idx.meta.tile_meters.max(1.0);
    let agents: Vec<OverlayAgent> = idx
        .year_agents
        .get(&year)
        .map(|list| {
            list.iter()
                .map(|a| OverlayAgent {
                    id: a.id,
                    x: a.x,
                    y: a.y,
                    endo: a.homeothermy,
                })
                .collect()
        })
        .unwrap_or_default();
    let assemblies: Vec<OverlayAssembly> = idx
        .year_assemblies
        .get(&year)
        .map(|list| {
            list.iter()
                .map(|a| OverlayAssembly {
                    id: a.id,
                    x: a.x_m / tm,
                    y: a.y_m / tm,
                    nodes: a.node_count,
                })
                .collect()
        })
        .unwrap_or_default();
    let communities: Vec<OverlayCommunity> = idx
        .communities
        .get(&year)
        .map(|list| {
            list.iter()
                .map(|c| OverlayCommunity {
                    id: &c.id,
                    layer: c.layer.key(),
                    member_count: c.members.len(),
                    centroid: c.centroid,
                    hull: &c.hull,
                })
                .collect()
        })
        .unwrap_or_default();
    Json(OverlayResponse {
        year,
        agents,
        assemblies,
        communities,
    })
    .into_response()
}

async fn api_network(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Json(build_agent_network(idx, &hyd, year)).into_response()
}

async fn api_culture(
    State(store): State<Arc<WorldStore>>,
    Path(year): Path<u32>,
    Query(q): Query<EntityQuery>,
) -> Response {
    let slot = parse_run(q.run.as_deref());
    let Some(idx) = store.index(slot) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(hyd) = store.get_year(slot, year) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Json(build_culture_network(idx, &hyd, year)).into_response()
}

pub fn build_router(store: Arc<WorldStore>) -> Router {
    Router::new()
        .route("/", get(map_page))
        .route("/chronicle", get(chronicle_page))
        .route("/network", get(network_page))
        .route("/culture", get(culture_page))
        .route("/lab", get(lab_page))
        .route("/partial/tile", get(partial_tile))
        .route("/partial/agent/:id", get(partial_agent))
        .route("/partial/community/:cid", get(partial_community))
        .route("/partial/assembly/:aid", get(partial_assembly))
        .route("/api/meta", get(api_meta))
        .route("/api/year/:year/raster/:layer", get(api_raster))
        .route("/api/year/:year/overlay", get(api_overlay))
        .route("/api/network/:year", get(api_network))
        .route("/api/culture/:year", get(api_culture))
        .route("/assets/style.css", get(css_handler))
        .route("/assets/app.js", get(js_handler))
        .with_state(store)
}

pub async fn serve(store: Arc<WorldStore>, bind: &str, port: u16) -> Result<(), String> {
    let addr = format!("{bind}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("bind {addr}: {e}"))?;
    let app = build_router(store);
    axum::serve(listener, app)
        .await
        .map_err(|e| format!("serve error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use unosim_core::ProfileConfig;
    use unosim_sim::run_sweep_to_archive;

    async fn http_get_bytes(addr: SocketAddr, path: &str) -> (u16, Vec<u8>) {
        let p = path.to_string();
        tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            let req = format!("GET {p} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
            stream.write_all(req.as_bytes()).unwrap();
            let mut buf = Vec::new();
            stream.read_to_end(&mut buf).unwrap();
            let sep = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            let head = std::str::from_utf8(&buf[..sep]).unwrap();
            let status = head
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse::<u16>()
                .unwrap();
            (status, buf[sep + 4..].to_vec())
        })
        .await
        .unwrap()
    }

    async fn http_get(addr: SocketAddr, path: &str) -> (u16, String) {
        let (st, b) = http_get_bytes(addr, path).await;
        (st, String::from_utf8_lossy(&b).to_string())
    }

    #[tokio::test]
    async fn server_renders_all_5_maud_tabs_partials_rasters_and_rejects_oob_cleanly() {
        let path_a = std::env::temp_dir().join(format!("unosim_srv_a_{}.sqlite", std::process::id()));
        let path_b = std::env::temp_dir().join(format!("unosim_srv_b_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path_a);
        let _ = std::fs::remove_file(&path_b);
        let _ = run_sweep_to_archive(ProfileConfig::research_default(42, 64), 2, 30, false, &path_a, |_, _| {})
            .expect("sweep a");
        let mut cfg_b = ProfileConfig::research_default(42, 64);
        cfg_b.ablations.ablate_imitation = true;
        let _ = run_sweep_to_archive(cfg_b, 1, 30, false, &path_b, |_, _| {}).expect("sweep b");

        let store = Arc::new(WorldStore::open(&path_a, Some(&path_b)).expect("open"));
        let sample_agent = store.primary().year_agents.get(&0).and_then(|v| v.first()).map(|a| a.id);
        let sample_comm = store
            .primary()
            .communities
            .get(&0)
            .and_then(|v| v.first())
            .map(|c| c.id.clone());
        let sample_asm = store
            .primary()
            .year_assemblies
            .get(&1)
            .and_then(|v| v.first())
            .map(|a| a.id);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(store);
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        for route in ["/", "/chronicle", "/network", "/culture", "/lab"] {
            let (status, body) = http_get(addr, route).await;
            assert_eq!(status, 200, "route {route}");
            assert!(body.contains("<!DOCTYPE html>"));
            assert!(
                !body.contains("src=\"http") && !body.contains("href=\"http"),
                "zero external CDNs on {route}"
            );
        }
        // Lab tab defaults to latest aligned year (1, not 2) and includes SVG divergence curves
        let (_, lab_body) = http_get(addr, "/lab").await;
        assert!(lab_body.contains("data-year=\"1\""), "Lab must default to latest aligned year 1 on 2y vs 1y mismatch");
        assert!(lab_body.contains("Overlaid Divergence Curves"), "Lab must render SVG divergence curves");
        assert!(lab_body.contains("chart-svg"), "Lab must include SVG charts");

        // Culture tab has search box
        let (_, cult_body) = http_get(addr, "/culture").await;
        assert!(cult_body.contains("id=\"culture-search\""));

        // API endpoints (primary + compare)
        assert_eq!(http_get(addr, "/api/meta").await.0, 200);
        assert_eq!(http_get(addr, "/api/year/1/overlay").await.0, 200);
        assert_eq!(http_get(addr, "/api/year/1/overlay?run=compare").await.0, 200);
        assert_eq!(http_get(addr, "/api/year/2/raster/terrain?run=compare").await.0, 404);
        assert_eq!(http_get(addr, "/api/network/1").await.0, 200);
        assert_eq!(http_get(addr, "/api/culture/1").await.0, 200);

        let (st_r, bytes_r) = http_get_bytes(addr, "/api/year/1/raster/terrain").await;
        assert_eq!(st_r, 200);
        assert_eq!(bytes_r.len(), 64 * 64 * 4);

        // Entity partials: valid + unknown year 404 + unknown ID 404
        assert_eq!(http_get(addr, "/partial/tile?year=1&x=10&y=10").await.0, 200);
        assert!(matches!(
            http_get(addr, "/partial/tile?year=1&x=9999&y=9999").await.0,
            400 | 404
        ));
        if let Some(aid) = sample_agent {
            assert_eq!(http_get(addr, &format!("/partial/agent/{aid}?year=0")).await.0, 200);
            assert_eq!(http_get(addr, &format!("/partial/agent/{aid}?year=9999")).await.0, 404);
        }
        if let Some(cid) = sample_comm {
            assert_eq!(http_get(addr, &format!("/partial/community/{cid}?year=0")).await.0, 200);
            assert_eq!(http_get(addr, &format!("/partial/community/{cid}?year=9999")).await.0, 404);
        }
        if let Some(asmid) = sample_asm {
            assert_eq!(http_get(addr, &format!("/partial/assembly/{asmid}?year=1")).await.0, 200);
            assert_eq!(http_get(addr, &format!("/partial/assembly/{asmid}?year=9999")).await.0, 404);
        }
        assert_eq!(http_get(addr, "/partial/agent/999999999?year=0").await.0, 404);
        assert_eq!(http_get(addr, "/partial/assembly/999999999?year=1").await.0, 404);
        assert_eq!(http_get(addr, "/partial/community/NO_SUCH?year=0").await.0, 404);
        assert_eq!(http_get(addr, "/api/year/999/raster/terrain").await.0, 404);
        assert_eq!(http_get(addr, "/api/year/1/raster/nonexistent").await.0, 400);

        handle.abort();
        let _ = std::fs::remove_file(&path_a);
        let _ = std::fs::remove_file(&path_b);
    }

    #[tokio::test]
    async fn server_handles_extinct_zero_population_archive_cleanly() {
        let path = std::env::temp_dir().join(format!("unosim_srv_extinct_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        // 0 initial agents guarantees population == 0 across Y0 and Y1
        let _ = run_sweep_to_archive(ProfileConfig::research_default(42, 64), 1, 0, false, &path, |_, _| {})
            .expect("extinct sweep");
        let store = Arc::new(WorldStore::open(&path, None).expect("open extinct"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(store);
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        for route in [
            "/",
            "/chronicle",
            "/network",
            "/culture",
            "/lab",
            "/api/meta",
            "/api/year/1/overlay",
            "/api/year/1/raster/terrain",
            "/api/network/1",
            "/api/culture/1",
            "/partial/tile?year=1&x=10&y=10",
        ] {
            let (status, _) = http_get(addr, route).await;
            assert_eq!(status, 200, "extinct route {route}");
        }

        handle.abort();
        let _ = std::fs::remove_file(&path);
    }
}
