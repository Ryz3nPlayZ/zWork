//! `POST /api/account/delete`: a signed-in person deletes their account.
//!
//! First what other companies hold: connected apps at Composio, and the
//! customer at Stripe, which also ends every plan. If one of them can't be
//! reached it stops there, so nobody keeps paying for an account that is gone,
//! and trying again picks up where it stopped. Then everything here, in one go,
//! with the sign-in server's tables (same database).
//!
//! What stays: the numbers of past requests (model, tokens, cost), under a
//! made-up id and without any text, and the payments Stripe has to keep.
//! ponytail: signing up again starts a new free allowance; remember a hash of
//! the email for a week if people abuse that.

use axum::{
    extract::{Json, State},
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use super::{
    audit_admin_action, composio_request_headers, ensure_gateway_access,
    http_body::{self, CappedBody},
    resolve_app_user, rooms, stripe_subscription, stripe_url, AppState, AppUser, COMPOSIO_BASE_URL,
};

#[derive(Deserialize)]
pub struct DeleteAccount {
    /// The account's own address, so nothing deletes an account by accident.
    email: String,
}

pub async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DeleteAccount>,
) -> Result<StatusCode, (StatusCode, String)> {
    let access = ensure_gateway_access(&state, &headers).await.map_err(|s| (s, "access_denied".to_string()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|s| (s, "user_lookup_failed".to_string()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".to_string()))?;
    if user.email.trim().is_empty() || !body.email.trim().eq_ignore_ascii_case(user.email.trim()) {
        return Err((StatusCode::BAD_REQUEST, "email_does_not_match".to_string()));
    }
    let stopped = |what: &'static str| {
        move |why: String| {
            tracing::error!("an account wasn't deleted, {what}: {why}");
            (StatusCode::BAD_GATEWAY, what.to_string())
        }
    };
    let db_failed = |e: sqlx::Error| {
        tracing::error!("an account wasn't deleted: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "not_deleted".to_string())
    };

    let mut ids: Vec<String> = sqlx::query_scalar("SELECT alias_id FROM app_user_aliases WHERE user_id = $1")
        .bind(&user.user_id)
        .fetch_all(&state.db)
        .await
        .map_err(db_failed)?;
    ids.push(user.user_id.clone());

    disconnect_apps(&state, &ids).await.map_err(stopped("apps_not_disconnected"))?;
    end_payments(&state, &user).await.map_err(stopped("plan_not_ended"))?;
    leave_groups(&state.db, &ids).await.map_err(db_failed)?;
    delete_rows(&state.db, &ids, user.email.trim()).await.map_err(db_failed)?;
    forget_in_usage_information(&state, &ids).await;
    audit_admin_action(&state, None, "account_deleted", None, Some(json!({ "tier": user.tier }))).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes every app the person connected (Gmail, Calendar...).
async fn disconnect_apps(state: &AppState, ids: &[String]) -> Result<(), String> {
    if state.composio_api_key.is_empty() {
        return Ok(());
    }
    // COMPOSIO_API_BASE is only for trying the server against a stand-in.
    let base = std::env::var("COMPOSIO_API_BASE").unwrap_or_else(|_| COMPOSIO_BASE_URL.to_string());
    let headers = composio_request_headers(&state.composio_api_key);
    'ids: for id in ids {
        let list = format!("{base}/connected_accounts?user_ids={}", urlencoding::encode(id));
        // The list comes a page at a time, so read it again until it's empty.
        for _ in 0..20 {
            let reply = state.http_client.get(&list).headers(headers.clone()).send().await.map_err(|e| e.to_string())?;
            if !reply.status().is_success() {
                return Err(reply.error_text().await);
            }
            let page: Value = reply.json_capped(http_body::API).await.map_err(|e| e.to_string())?;
            let accounts: Vec<&str> = page["items"].as_array().into_iter().flatten().filter_map(|a| a["id"].as_str()).collect();
            if accounts.is_empty() {
                continue 'ids;
            }
            for account in accounts {
                let url = format!("{base}/connected_accounts/{}", urlencoding::encode(account));
                let gone = state.http_client.delete(url).headers(headers.clone()).send().await.map_err(|e| e.to_string())?;
                if !gone.status().is_success() && gone.status() != reqwest::StatusCode::NOT_FOUND {
                    return Err(gone.error_text().await);
                }
            }
        }
        return Err("connected apps keep coming back".to_string());
    }
    Ok(())
}

/// Deletes the customer at Stripe, which ends all of their plans at once.
async fn end_payments(state: &AppState, user: &AppUser) -> Result<(), String> {
    let known = |id: &Option<String>| id.as_deref().map(str::trim).filter(|id| !id.is_empty()).map(str::to_string);
    let mut customers: Vec<String> = known(&user.stripe_customer_id).into_iter().collect();
    // The plan can sit under another customer after two sign-ins were merged.
    if let Some(id) = known(&user.subscription_id) {
        let owner = stripe_subscription(state, &id).await?.and_then(|s| s["customer"].as_str().map(str::to_string));
        customers.extend(owner.filter(|o| !customers.contains(o)));
    }
    for customer in customers {
        let reply = state
            .http_client
            .delete(stripe_url(&format!("customers/{}", urlencoding::encode(&customer))))
            .bearer_auth(&state.stripe_secret_key)
            .timeout(std::time::Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        // Not found: deleted on an earlier try.
        if !reply.status().is_success() && reply.status() != reqwest::StatusCode::NOT_FOUND {
            return Err(reply.error_text().await);
        }
    }
    Ok(())
}

/// PostHog knows people by our id, with their name and email. Those go; what
/// is left is counted under an id that means nothing any more. The account is
/// gone by now, so a failure is only logged.
async fn forget_in_usage_information(state: &AppState, ids: &[String]) {
    if state.posthog_key.trim().is_empty() {
        return;
    }
    let url = format!("{}/capture/", state.posthog_host.trim_end_matches('/'));
    for id in ids {
        let event = json!({
            "api_key": state.posthog_key,
            "event": "account_deleted",
            "distinct_id": id,
            "properties": { "$unset": ["email", "name", "access_code"] },
        });
        let sent = state.posthog_client.post(&url).json(&event).send().await.and_then(|r| r.error_for_status());
        if let Err(e) = sent {
            tracing::error!("a deleted person's name and email are still in PostHog: {e}");
        }
    }
}

/// Leaves every group chat, so each one goes on under someone else or, with
/// nobody left in it, is deleted.
async fn leave_groups(db: &PgPool, ids: &[String]) -> Result<(), sqlx::Error> {
    let rooms = sqlx::query("SELECT room_id, user_id FROM chat_room_members WHERE user_id = ANY($1)").bind(ids).fetch_all(db).await?;
    for row in rooms {
        let me: String = row.get("user_id");
        match rooms::remove_member(db, row.get("room_id"), &me, &me).await {
            Ok(()) | Err(rooms::RoomError::NotFound) => {}
            Err(_) => return Err(sqlx::Error::Protocol("couldn't leave a group chat".into())),
        }
    }
    Ok(())
}

/// Everything stored about these ids. All of it goes, or none.
async fn delete_rows(db: &PgPool, ids: &[String], email: &str) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    for sql in [
        "DELETE FROM chat_room_messages WHERE author_id = ANY($1)",
        "DELETE FROM chat_room_invites WHERE created_by = ANY($1)",
        "DELETE FROM web_chats WHERE user_id = ANY($1)",
        "DELETE FROM log_reports WHERE user_id = ANY($1)",
        "DELETE FROM desktop_auth_codes WHERE user_id = ANY($1)",
        "DELETE FROM desktop_access_tokens WHERE user_id = ANY($1)",
        "UPDATE admin_audit_log SET target_user_id = NULL, metadata = metadata - 'customer' - 'subscription' WHERE target_user_id = ANY($1)",
        "UPDATE gateway_attempts SET error_message = NULL, error_detail = NULL \
         WHERE request_id IN (SELECT id FROM gateway_requests WHERE user_id = ANY($1))",
    ] {
        sqlx::query(sql).bind(ids).execute(&mut *tx).await?;
    }
    sqlx::query(
        "UPDATE gateway_requests SET user_id = $2, chat_id = NULL, project_id = NULL, \
         request_payload = NULL, response_payload = NULL, routing_decision = NULL, failure_history = NULL \
         WHERE user_id = ANY($1)",
    )
    .bind(ids)
    .bind(format!("deleted-{}", uuid::Uuid::new_v4()))
    .execute(&mut *tx)
    .await?;

    // The sign-in server's tables, `users` from the first version, and emails to
    // us that haven't gone out yet.
    for (table, sql) in [
        ("owner_mail", "DELETE FROM owner_mail WHERE cardinality($1::text[]) > 0 AND lower(reply_to) = lower($2)"),
        ("\"session\"", "DELETE FROM \"session\" WHERE \"userId\" IN (SELECT id FROM \"user\" WHERE id = ANY($1) OR lower(email) = lower($2))"),
        ("\"account\"", "DELETE FROM \"account\" WHERE \"userId\" IN (SELECT id FROM \"user\" WHERE id = ANY($1) OR lower(email) = lower($2))"),
        ("\"user\"", "DELETE FROM \"user\" WHERE id = ANY($1) OR lower(email) = lower($2)"),
        ("users", "DELETE FROM users WHERE google_id = ANY($1) OR lower(email) = lower($2)"),
    ] {
        let there: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL").bind(table).fetch_one(&mut *tx).await?;
        if there {
            sqlx::query(sql).bind(ids).bind(email).execute(&mut *tx).await?;
        }
    }
    // Its links to other ids go with it.
    sqlx::query("DELETE FROM app_users WHERE user_id = ANY($1)").bind(ids).execute(&mut *tx).await?;
    tx.commit().await
}
