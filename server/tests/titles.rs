//! S4 parity check for `/api/titles`. Mirrors `server-tests/TitlesTests.cs`
//! (ADR 0033, S4 #126). Not every .NET case is ported — `RefreshMetadata`'s
//! MangaUpdates/Discover integration and the async sync-log timing tests are
//! covered at the level the Rust stub actually implements (see
//! `src/api/titles.rs`'s module doc).

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt; // oneshot

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        builder = builder.header("authorization", format!("Bearer {t}"));
    }
    let req = if let Some(b) = body {
        builder
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&b).unwrap()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };

    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

// ── GET /api/titles ──────────────────────────────────────────────────────

// spec: 032/FR-001
#[tokio::test]
async fn list_titles_empty_library_returns_empty_page() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", "/api/titles", Some(&token), None).await;
    assert_eq!(body["total"], 0);
    assert_eq!(body["items"].as_array().unwrap().len(), 0);
}

// spec: 032/FR-001
#[tokio::test]
async fn list_titles_returns_owned_titles() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t1 = common::seed_title(&state, "Naruto", false).await;
    let t2 = common::seed_title(&state, "Bleach", false).await;
    common::seed_user_title(&state, &admin.id, &t1).await;
    common::seed_user_title(&state, &admin.id, &t2).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", "/api/titles", Some(&token), None).await;
    assert_eq!(body["total"], 2);
}

// spec: 032/FR-001
#[tokio::test]
async fn list_titles_excludes_other_users_library() {
    let state = common::build_state().await;
    let user1 = common::seed_user(&state, "admin", "admin", true).await;
    let user2 = common::seed_user(&state, "member1", "member", false).await;
    let t = common::seed_title(&state, "Solo", false).await;
    common::seed_user_title(&state, &user2.id, &t).await;
    let token = common::token_for(&user1);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", "/api/titles", Some(&token), None).await;
    assert_eq!(body["total"], 0);
}

// spec: 032/FR-001
#[tokio::test]
async fn list_titles_hides_explicit_from_non_explicit_user() {
    let state = common::build_state().await;
    let member = common::seed_user(&state, "member1", "member", false).await;
    let t = common::seed_title(&state, "Hentai Title", true).await;
    common::seed_user_title(&state, &member.id, &t).await;
    let token = common::token_for(&member);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", "/api/titles", Some(&token), None).await;
    assert_eq!(body["total"], 0);
}

// spec: 032/FR-001
#[tokio::test]
async fn list_titles_shows_explicit_to_explicit_user() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Hentai Title", true).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", "/api/titles", Some(&token), None).await;
    assert_eq!(body["total"], 1);
}

// spec: 032/FR-001
#[tokio::test]
async fn list_titles_search_filters_by_title() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t1 = common::seed_title(&state, "Naruto", false).await;
    let t2 = common::seed_title(&state, "Bleach", false).await;
    common::seed_user_title(&state, &admin.id, &t1).await;
    common::seed_user_title(&state, &admin.id, &t2).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", "/api/titles?search=Naruto", Some(&token), None).await;
    assert_eq!(body["total"], 1);
    assert_eq!(body["items"][0]["title"], "Naruto");
}

// spec: 032/FR-001
#[tokio::test]
async fn list_titles_unauthorized_no_token() {
    let app = arrgh_server::api::router(common::build_state().await);
    let (status, _) = send(&app, "GET", "/api/titles", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// spec: 032/FR-001
#[tokio::test]
async fn list_titles_pagination_limit_applied() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    for i in 0..5 {
        let t = common::seed_title(&state, &format!("Title {i}"), false).await;
        common::seed_user_title(&state, &admin.id, &t).await;
    }
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", "/api/titles?limit=2", Some(&token), None).await;
    assert_eq!(body["total"], 5);
    assert_eq!(body["items"].as_array().unwrap().len(), 2);
    assert_eq!(body["limit"], 2);
}

// ── GET /api/titles/{id} ─────────────────────────────────────────────────

// spec: 032/FR-003
#[tokio::test]
async fn get_title_returns_title_when_owned() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["id"], t);
    assert_eq!(body["title"], "Naruto");
}

// spec: 032/FR-003
#[tokio::test]
async fn get_title_not_found_when_not_owned() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await; // no user_titles row
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// spec: 032/FR-002
#[tokio::test]
async fn get_title_reports_chapter_stats() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let c1 = common::seed_chapter(&state, &t, 1.0, true).await;
    common::seed_chapter(&state, &t, 2.0, true).await;
    common::seed_chapter(&state, &t, 3.0, false).await;
    common::mark_read(&state, &admin.id, &c1).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(body["total_chapters"], 3);
    assert_eq!(body["downloaded_chapters"], 2);
    assert_eq!(body["chapters_read"], 1);
}

// spec: 032/FR-002
#[tokio::test]
async fn get_title_is_local_false_when_has_sources() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    common::add_title_source(&state, &t, "mangadex").await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(body["is_local"], false);
}

// spec: 032/FR-002
#[tokio::test]
async fn get_title_has_sync_warnings_when_warning_exists() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    common::add_sync_warning(&state, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(body["has_sync_warnings"], true);
}

// ── GET /api/titles/new-releases ─────────────────────────────────────────

// spec: 032/FR-006
#[tokio::test]
async fn new_releases_returns_new_chapters() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let c = common::seed_chapter(&state, &t, 1.0, false).await;
    common::mark_new(&state, &c).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(&app, "GET", "/api/titles/new-releases", Some(&token), None).await;
    assert_eq!(body.as_array().unwrap().len(), 1);
    assert_eq!(body[0]["chapter_id"], c);
}

// ── DELETE /api/titles/{id} ───────────────────────────────────────────────

// spec: 032/FR-005
#[tokio::test]
async fn remove_title_no_content_when_owned() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "DELETE",
        &format!("/api/titles/{t}"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

// spec: 032/FR-005
#[tokio::test]
async fn remove_title_not_found_when_not_owned() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(&app, "DELETE", "/api/titles/ghost", Some(&token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// spec: 032/FR-005
#[tokio::test]
async fn remove_title_does_not_delete_title_when_other_user_still_has_it() {
    let state = common::build_state().await;
    let user1 = common::seed_user(&state, "admin", "admin", true).await;
    let user2 = common::seed_user(&state, "member1", "member", false).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &user1.id, &t).await;
    common::seed_user_title(&state, &user2.id, &t).await;
    let token = common::token_for(&user1);
    let app = arrgh_server::api::router(state.clone());

    send(
        &app,
        "DELETE",
        &format!("/api/titles/{t}"),
        Some(&token),
        None,
    )
    .await;

    let still_there: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM titles WHERE id = ?")
        .bind(&t)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(still_there, 1);
}

// spec: 032/FR-005
#[tokio::test]
async fn remove_title_deletes_title_when_last_user() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state.clone());

    send(
        &app,
        "DELETE",
        &format!("/api/titles/{t}"),
        Some(&token),
        None,
    )
    .await;

    let gone: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM titles WHERE id = ?")
        .bind(&t)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(gone, 0);
}

// ── PATCH /api/titles/{id} ────────────────────────────────────────────────

// spec: 032/FR-004
#[tokio::test]
async fn patch_title_updates_auto_download() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "PATCH",
        &format!("/api/titles/{t}"),
        Some(&token),
        Some(json!({ "auto_download": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(body["auto_download"], true);
}

// spec: 032/FR-004
#[tokio::test]
async fn patch_title_forbidden_is_explicit_for_member() {
    let state = common::build_state().await;
    let member = common::seed_user(&state, "member1", "member", false).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &member.id, &t).await;
    let token = common::token_for(&member);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "PATCH",
        &format!("/api/titles/{t}"),
        Some(&token),
        Some(json!({ "is_explicit": true })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

// spec: 032/FR-004
#[tokio::test]
async fn patch_title_unprocessable_invalid_reader_mode() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "PATCH",
        &format!("/api/titles/{t}"),
        Some(&token),
        Some(json!({ "reader_mode": "invalid" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

// spec: 032/FR-004
#[tokio::test]
async fn patch_title_sets_reader_mode() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    send(
        &app,
        "PATCH",
        &format!("/api/titles/{t}"),
        Some(&token),
        Some(json!({ "reader_mode": "scroll" })),
    )
    .await;

    let (_, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(body["reader_mode"], "scroll");
}

// spec: 032/FR-004
#[tokio::test]
async fn patch_title_admin_can_set_explicit() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "PATCH",
        &format!("/api/titles/{t}"),
        Some(&token),
        Some(json!({ "is_explicit": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(body["is_explicit"], true);
}

// spec: 032/FR-004
#[tokio::test]
async fn patch_title_unprocessable_invalid_content_type() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "PATCH",
        &format!("/api/titles/{t}"),
        Some(&token),
        Some(json!({ "content_type": "comic" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

// spec: 032/FR-004
#[tokio::test]
async fn patch_title_not_found_when_not_owned() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "PATCH",
        "/api/titles/ghost",
        Some(&token),
        Some(json!({ "auto_download": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ── POST /api/titles/{id}/sync ────────────────────────────────────────────

// spec: 032/FR-008
#[tokio::test]
async fn sync_title_accepted_when_source_links_exist() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    common::add_title_source(&state, &t, "mangadex").await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "POST",
        &format!("/api/titles/{t}/sync"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
}

// spec: 032/FR-008
#[tokio::test]
async fn sync_title_not_found_when_no_source_links() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "POST",
        &format!("/api/titles/{t}/sync"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// spec: 032/FR-008
#[tokio::test]
async fn sync_title_not_found_when_not_owned() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(&app, "POST", "/api/titles/ghost/sync", Some(&token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ── GET /api/titles/{id}/sync-log ─────────────────────────────────────────

// spec: 032/FR-009
#[tokio::test]
async fn get_sync_log_returns_entries() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    common::add_sync_log(&state, &t, "Syncing chapters from mangadex…").await;
    common::add_sync_log(&state, &t, "Synced 12 chapters from mangadex").await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (_, body) = send(
        &app,
        "GET",
        &format!("/api/titles/{t}/sync-log"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(body.as_array().unwrap().len(), 2);
}

// spec: 032/FR-009
#[tokio::test]
async fn get_sync_log_not_found_when_not_owned() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "GET",
        "/api/titles/ghost/sync-log",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ── POST /api/titles/{id}/refresh-metadata ────────────────────────────────

// spec: 032/FR-010
#[tokio::test]
async fn refresh_metadata_returns_404_when_title_not_owned() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "POST",
        "/api/titles/nonexistent/refresh-metadata",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// spec: 032/FR-010
#[tokio::test]
async fn refresh_metadata_returns_401_without_token() {
    let app = arrgh_server::api::router(common::build_state().await);
    let (status, _) = send(&app, "POST", "/api/titles/any/refresh-metadata", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// spec: 032/FR-010
#[tokio::test]
async fn refresh_metadata_clears_sync_warnings_and_returns_202() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    common::add_sync_warning(&state, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state.clone());

    let (status, _) = send(
        &app,
        "POST",
        &format!("/api/titles/{t}/refresh-metadata"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let warnings: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sync_warnings WHERE title_id = ?")
        .bind(&t)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(warnings, 0);
}

// ── #211: content type changes ───────────────────────────────────────────

// spec: 032/FR-004
#[tokio::test]
async fn patch_title_admin_can_set_hentai_content_type() {
    let state = common::build_state().await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Some Doujin", true).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state);

    let (status, _) = send(
        &app,
        "PATCH",
        &format!("/api/titles/{t}"),
        Some(&token),
        Some(json!({ "content_type": "hentai" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(body["content_type"], "hentai");
}

// spec: 032/FR-004
#[tokio::test]
async fn patch_content_type_drops_sources_that_dont_serve_the_new_type() {
    let mock = common::start_mock_plugin_host("[]", true).await;
    let state = common::build_state_with_plugin_host(&mock).await;
    common::seed_external_source(&state, "mangadex", "manga,manhua", 10).await;
    common::seed_external_source(&state, "novelfull", "novel", 40).await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Mislabelled", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    common::add_title_source(&state, &t, "mangadex").await;
    common::add_title_source(&state, &t, "novelfull").await;
    let c = common::seed_chapter(&state, &t, 1.0, false).await;
    common::add_chapter_source(&state, &c, "mangadex").await;
    common::add_chapter_source(&state, &c, "novelfull").await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state.clone());

    let (status, _) = send(
        &app,
        "PATCH",
        &format!("/api/titles/{t}"),
        Some(&token),
        Some(json!({ "content_type": "novel" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let st: String = sqlx::query_scalar("SELECT sync_status FROM titles WHERE id = ?")
            .bind(&t)
            .fetch_one(&state.db)
            .await
            .unwrap();
        if st == "ready" {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "re-match never finished"
        );
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    let title_srcs: Vec<String> =
        sqlx::query_scalar("SELECT source FROM title_sources WHERE title_id = ? ORDER BY source")
            .bind(&t)
            .fetch_all(&state.db)
            .await
            .unwrap();
    assert_eq!(title_srcs, vec!["novelfull"]);
    let chapter_srcs: Vec<String> =
        sqlx::query_scalar("SELECT source FROM chapter_sources WHERE chapter_id = ?")
            .bind(&c)
            .fetch_all(&state.db)
            .await
            .unwrap();
    assert_eq!(chapter_srcs, vec!["novelfull"]);
}

// ── aliases (spec 033/#193) ───────────────────────────────────────────────

// spec: 033/FR-001
#[tokio::test]
async fn post_alias_links_a_source_only_findable_by_the_alias() {
    let mock = common::start_mock_search_by_query(
        &[(
            "The Primal Hunter",
            r#"[{"id":"the-primal-hunter","title":"The Primal Hunter"}]"#,
        )],
        r#"[{"source_id":"ch-1","number":1.0}]"#,
    )
    .await;
    let state = common::build_state_with_plugin_host(&mock).await;
    common::seed_external_source(&state, "royalroad", "novel", 10).await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "The Primal Hunter in a Ruined World", false).await;
    arrgh_server::titles::update_content_type(&state.db, &t, "novel")
        .await
        .unwrap();
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state.clone());

    let (status, _) = send(
        &app,
        "POST",
        &format!("/api/titles/{t}/aliases"),
        Some(&token),
        Some(json!({ "alias": "The Primal Hunter" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let st: String = sqlx::query_scalar("SELECT sync_status FROM titles WHERE id = ?")
            .bind(&t)
            .fetch_one(&state.db)
            .await
            .unwrap();
        if st == "ready" {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "match never finished");
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }

    let source_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM title_sources WHERE title_id = ?")
            .bind(&t)
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(source_count, 1);

    let (_, body) = send(&app, "GET", &format!("/api/titles/{t}"), Some(&token), None).await;
    assert_eq!(body["aliases"], json!(["The Primal Hunter"]));
}

// spec: 033/FR-001
#[tokio::test]
async fn post_alias_rejects_empty_and_dedups_case_insensitive_duplicate() {
    let mock = common::start_mock_plugin_host("[]", false).await;
    let state = common::build_state_with_plugin_host(&mock).await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state.clone());

    let (status, _) = send(
        &app,
        "POST",
        &format!("/api/titles/{t}/aliases"),
        Some(&token),
        Some(json!({ "alias": "   " })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    for _ in 0..2 {
        let (status, _) = send(
            &app,
            "POST",
            &format!("/api/titles/{t}/aliases"),
            Some(&token),
            Some(json!({ "alias": "NARUTO Shippuden" })),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM title_aliases WHERE title_id = ?")
        .bind(&t)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

// spec: 033/FR-002
#[tokio::test]
async fn delete_alias_removes_it_without_triggering_a_rematch() {
    let mock = common::start_mock_plugin_host("[]", false).await;
    let state = common::build_state_with_plugin_host(&mock).await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let t = common::seed_title(&state, "Naruto", false).await;
    common::seed_user_title(&state, &admin.id, &t).await;
    arrgh_server::titles::insert_title_alias(&state.db, &t, "Naruto Shippuden")
        .await
        .unwrap();
    let token = common::token_for(&admin);
    let app = arrgh_server::api::router(state.clone());

    let (status, _) = send(
        &app,
        "DELETE",
        &format!("/api/titles/{t}/aliases/Naruto%20Shippuden"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM title_aliases WHERE title_id = ?")
        .bind(&t)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);

    let st: String = sqlx::query_scalar("SELECT sync_status FROM titles WHERE id = ?")
        .bind(&t)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(st, "ready");

    let (status, _) = send(
        &app,
        "DELETE",
        &format!("/api/titles/{t}/aliases/does-not-exist"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn localization_import_refresh_search_and_display_are_consistent() {
    let mock = common::start_mock_routes(&[
        ("/manga/md", 200, r#"{"data":{"attributes":{"originalLanguage":"ja",
            "title":{"ja":"原題"},"altTitles":[{"uk":"Українська назва"},{"ru":"Русское название"}],
            "links":{"al":"17"}}}}"#),
        ("/", 200, r#"{"data":{"Media":{"countryOfOrigin":"JP",
            "title":{"native":"原題","english":"English [Title]","romaji":"Gendai"},
            "synonyms":["Other title"]}}}"#),
        ("/series/42", 200, r#"{"title":"MangaUpdates title","associated":[{"title":"Українська назва"},{"title":"別名"}]}"#),
        ("/com-x/manga/comx-1/meta", 200, r#"{"title":"Русское издание","aliases":["Com-X alternate"],"cover_url":"https://example.test/comx-cover.png"}"#),
        ("/mangadex/search", 200, r#"[{"id":"wrong","title":"Stable folder title"}]"#),
        ("/mangadex/manga/wrong/chapters", 200, r#"[{"source_id":"wrong-chapter","number":1.0}]"#),
    ]).await;
    let state = common::build_discover_state(&mock).await;
    // A re-match could find a different cover/edition for the same work. The
    // existing MangaDex association takes precedence over another search hit.
    common::seed_external_source(&state, "mangadex", "manga", 10).await;
    let admin = common::seed_user(&state, "admin", "admin", true).await;
    let member = common::seed_user(&state, "member", "member", true).await;
    let token = common::token_for(&admin);
    let member_token = common::token_for(&member);
    let id = common::seed_title(&state, "Stable folder title", false).await;
    let fallback_id = common::seed_title(&state, "Only canonical", false).await;
    for user in [&admin, &member] {
        common::seed_user_title(&state, &user.id, &id).await;
    }
    common::seed_user_title(&state, &admin.id, &fallback_id).await;
    let chapter = common::seed_chapter(&state, &id, 1.0, true).await;
    common::mark_new(&state, &chapter).await;
    common::mark_read(&state, &member.id, &chapter).await;
    sqlx::query(
        "UPDATE titles SET metadata_source = 'mangadex', metadata_source_id = 'md',
         mangaupdates_id = '42', local_path = '/stored/work', download_dir = '/stored/dl' WHERE id = ?",
    )
    .bind(&id).execute(&state.db).await.unwrap();
    sqlx::query("UPDATE chapters SET local_path = '/stored/dl/1.cbz' WHERE id = ?")
        .bind(&chapter)
        .execute(&state.db)
        .await
        .unwrap();
    for (source, source_id) in [("mangadex", "md"), ("com-x", "comx-1")] {
        arrgh_server::titles::insert_title_source(&state.db, &id, source, source_id)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO chapter_sources VALUES ('existing-link', ?, 'mangadex', 'chapter-upstream')",
    )
    .bind(&chapter)
    .execute(&state.db)
    .await
    .unwrap();
    arrgh_server::titles::insert_title_alias(&state.db, &id, "Ручна назва")
        .await
        .unwrap();

    let app = arrgh_server::api::router(state.clone());
    let uri = format!("/api/titles/{id}");
    let refresh = format!("{uri}/refresh-metadata");
    let detail = || send(&app, "GET", &uri, Some(&token), None);
    async fn wait_ready(state: &arrgh_server::state::AppState, id: &str) {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let status: String =
                    sqlx::query_scalar("SELECT sync_status FROM titles WHERE id = ?")
                        .bind(id)
                        .fetch_one(&state.db)
                        .await
                        .unwrap();
                if status == "ready" {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
    }

    assert_eq!(
        send(&app, "POST", &refresh, Some(&token), None).await.0,
        StatusCode::ACCEPTED
    );
    wait_ready(&state, &id).await;
    let (_, body) = detail().await;
    assert_eq!(body["title"], "Stable folder title");
    assert_eq!(body["cover_url"], "https://example.test/comx-cover.png");
    assert_eq!(body["display_title"], "Українська назва");
    assert_eq!(body["original_title"], "原題");
    let aliases = body["aliases"].as_array().unwrap();
    assert!(aliases.iter().all(Value::is_string));
    assert_eq!(
        aliases
            .iter()
            .filter(|alias| **alias == "Українська назва")
            .count(),
        1
    );
    let names = body["localized_titles"].as_array().unwrap();
    for (alias, language, source) in [
        ("Українська назва", "uk", "mangadex"),
        ("原題", "ja", "anilist"),
        ("English [Title]", "en", "anilist"),
        ("Gendai", "ja-latn", "anilist"),
        ("Русское издание", "ru", "com-x"),
    ] {
        assert!(names.iter().any(|row| row["alias"] == alias
            && row["language"] == language
            && row["source"] == source));
    }
    let original_count = names.len();
    let manual = names
        .iter()
        .find(|row| row["alias"] == "Ручна назва")
        .unwrap();
    let manual_id = manual["id"].as_str().unwrap();
    let english_id = names
        .iter()
        .find(|row| row["alias"] == "English [Title]")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    assert_eq!(
        send(
            &app,
            "PATCH",
            &format!("{uri}/localized-titles/{manual_id}"),
            Some(&token),
            Some(json!({ "language": "uk" }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &app,
            "PATCH",
            &format!("{uri}/localized-titles/{english_id}"),
            Some(&token),
            Some(json!({ "language": "en-gb" }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &app,
            "PATCH",
            &uri,
            Some(&token),
            Some(json!({"cover_url":"https://example.test/manual.png"}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(&app, "POST", &refresh, Some(&token), None).await.0,
        StatusCode::ACCEPTED
    );
    wait_ready(&state, &id).await;
    let (_, refreshed) = detail().await;
    assert_eq!(refreshed["cover_url"], "https://example.test/manual.png");
    assert_eq!(refreshed["display_title"], "Ручна назва");
    assert_eq!(
        refreshed["localized_titles"].as_array().unwrap().len(),
        original_count
    );
    assert!(refreshed["localized_titles"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["id"] == english_id
            && row["language"] == "en-gb"
            && row["user_managed"] == true));

    for term in ["УКРАЇНСЬКА", "русское", "gEnDaI", "[TITLE]"] {
        let query = format!("/api/titles?search={}", urlencoding::encode(term));
        let (status, results) = send(&app, "GET", &query, Some(&token), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(results["total"], 1, "term {term}");
        assert_eq!(results["items"][0]["id"], id);
        assert_eq!(results["items"][0]["display_title"], "Ручна назва");
    }

    let (status, _) = send(
        &app, "PUT", "/api/settings/metadata", Some(&token),
        Some(json!({ "preferred_metadata_language": "fr", "metadata_language_priority": ["ko", "ja"] })),
    ).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail().await.1["display_title"], "原題");

    let (status, preferences) = send(&app, "PUT", "/api/settings/metadata", Some(&token),
        Some(json!({ "preferred_metadata_language": "en-GB", "metadata_language_priority": ["fr", "ja"] }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preferences["preferred_metadata_language"], "en-gb");
    assert_eq!(detail().await.1["display_title"], "English [Title]");
    assert_eq!(
        send(&app, "GET", &uri, Some(&member_token), None).await.1["display_title"],
        "Ручна назва"
    );
    let (_, fallback) = send(
        &app,
        "GET",
        &format!("/api/titles/{fallback_id}"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(fallback["display_title"], "Only canonical");

    let display = format!("{uri}/display-title");
    assert_eq!(
        send(
            &app,
            "PUT",
            &display,
            Some(&token),
            Some(json!({ "mode": "alias", "alias_id": manual_id }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, releases) = send(&app, "GET", "/api/titles/new-releases", Some(&token), None).await;
    assert_eq!(releases[0]["display_title"], "Ручна назва");
    assert_eq!(releases[0]["manga_title"], "Stable folder title");
    assert_eq!(releases[0]["original_title"], "原題");
    assert_eq!(
        send(
            &app,
            "PUT",
            &format!("/api/titles/{fallback_id}/display-title"),
            Some(&token),
            Some(json!({ "mode": "alias", "alias_id": manual_id }))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            "PUT",
            &display,
            Some(&token),
            Some(json!({ "mode": "canonical" }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(detail().await.1["display_title"], "Stable folder title");
    assert_eq!(
        send(
            &app,
            "PUT",
            &display,
            Some(&token),
            Some(json!({ "mode": "auto" }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(detail().await.1["display_title"], "English [Title]");

    let stable: (
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        bool,
    ) = sqlx::query_as(
        "SELECT t.id, t.local_path, t.download_dir, t.metadata_source_id, c.id, c.local_path,
              cs.source_id, ts.source_id, p.completed FROM titles t
             JOIN chapters c ON c.title_id = t.id JOIN chapter_sources cs ON cs.chapter_id = c.id
             JOIN title_sources ts ON ts.title_id = t.id AND ts.source = 'mangadex'
             JOIN read_progress p ON p.chapter_id = c.id WHERE t.id = ?",
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(
        stable,
        (
            id,
            "/stored/work".into(),
            "/stored/dl".into(),
            "md".into(),
            chapter,
            "/stored/dl/1.cbz".into(),
            "chapter-upstream".into(),
            "md".into(),
            true
        )
    );
}

#[tokio::test]
async fn descriptions_and_ratings_follow_account_priorities_without_reimport() {
    use arrgh_server::localization::ImportedTitle;
    use arrgh_server::metadata::values::{self, Description, Payload, Rating};

    let state = common::build_state().await;
    let user = common::seed_user(&state, "admin", "admin", true).await;
    let id = common::seed_title(&state, "Canonical", false).await;
    common::seed_user_title(&state, &user.id, &id).await;
    for (source, language, heading, text, score, scale) in [
        ("anilist", "en", "English", "English synopsis", 85.0, 100.0),
        ("fixture", "uk", "Українська", "Український опис", 9.0, 10.0),
    ] {
        values::save(
            &state.db,
            &id,
            source,
            "external-1",
            Payload {
                titles: vec![ImportedTitle {
                    source: None,
                    title: heading.into(),
                    language: Some(language.into()),
                    is_original: false,
                }],
                descriptions: vec![Description {
                    text: text.into(),
                    language: Some(language.into()),
                }],
                rating: Rating::new(source, score, scale, Some(25)),
            },
        )
        .await
        .unwrap();
    }

    let token = common::token_for(&user);
    let app = arrgh_server::api::router(state);
    let uri = format!("/api/titles/{id}");
    let detail = || send(&app, "GET", &uri, Some(&token), None);
    let (_, initial) = detail().await;
    assert_eq!(initial["display_title"], "Українська");
    assert_eq!(initial["description"], "Український опис");
    assert_eq!(initial["ratings"].as_array().unwrap().len(), 2);
    assert_eq!(initial["source_metadata"][0]["external_id"], "external-1");
    assert_eq!(initial["localized_titles"][0]["external_id"], "external-1");

    let (status, _) = send(
        &app,
        "PUT",
        "/api/settings/metadata",
        Some(&token),
        Some(json!({
            "metadata_language_priority":["en", "uk"],
            "rating_source_priority":["fixture", "anilist"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, updated) = detail().await;
    assert_eq!(updated["display_title"], "English");
    assert_eq!(updated["description"], "English synopsis");
    assert_eq!(updated["ratings"][0]["source"], "fixture");
    assert_eq!(updated["ratings"][1]["normalized"], 8.5);
    assert_eq!(updated["ratings"][1]["scale"], 100.0);
    assert_eq!(updated["ratings"][1]["votes"], 25);
}
