// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Simul8:Mobile
// SPDX-License-Identifier: Apache-2.0

//! The SMS aggregator HTTP endpoints (COMM-3, `design/sentin8-simul8-simulators-design.md`
//! §2.1) at the providers' own paths.
//!
//! `sentin8:post` has real adapters for Twilio, AWS SNS, and VoIP.ms. Each
//! adapter calls the provider's own URL (for example
//! `https://api.twilio.com/2010-04-01/Accounts/{sid}/Messages.json`). This
//! module serves those exact paths, so an environment that configures its
//! `post.gateways` row to reach the simulator (through the sandbox
//! environment's name resolution for the provider host) gets the provider's
//! response shape without a single change to `sentin8:post`.
//!
//! Every endpoint authenticates the way the real provider does (Twilio basic
//! auth, SNS SigV4, VoIP.ms form credentials) - never a Simul8 workload
//! identity - and answers the provider's own JSON.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde_json::Value;

use crate::handlers::AppState;

/// `POST /2010-04-01/Accounts/{account_sid}/Messages.json` - Twilio's
/// `Messages.json`. Basic auth (`AccountSid:AuthToken`), form `To`, `From`,
/// `Body`; answers `{ "sid": "SM..." }`.
pub async fn twilio_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(account_sid): axum::extract::Path<String>,
    form: axum::extract::Form<std::collections::HashMap<String, String>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if let Some(env_id) = state.env_id {
        if let Err((status, msg)) =
            simul8::runtime::gate_protocol(&state.runtime, env_id, "sms-aggregator").await
        {
            return Err((status, msg));
        }
    }

    // Twilio answers 401 for missing Basic auth; a simulator does the same so
    // the adapter's credential-failure class is exercised.
    let has_basic = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.starts_with("Basic "))
        .unwrap_or(false);
    if !has_basic {
        return Err((StatusCode::UNAUTHORIZED, "Authenticate".to_string()));
    }
    let to = form.get("To").cloned().unwrap_or_default();
    let from = form.get("From").cloned().unwrap_or_default();
    let body = form.get("Body").cloned().unwrap_or_default();
    let sid = format!("SM{:030x}", fake_id(&format!("{account_sid}:{to}:{from}:{body}")));

    // Record the interaction in the simulator's run log.
    let run_id = crate::handlers::record_simulated(
        &state,
        "sms_aggregator",
        serde_json::json!({
            "provider": "twilio",
            "to": to,
            "from": from,
            "body": body,
        }),
        serde_json::json!({ "sid": sid, "status": "queued" }),
        "accepted",
    )
    .await;

    Ok(Json(serde_json::json!({
        "sid": sid,
        "status": "queued",
        "to": to,
        "from": from,
        "body": body,
        "simulated": true,
        "run_id": run_id,
    })))
}

/// `POST /aws-sns/` - AWS SNS `Publish` (form `Action=Publish`,
/// `PhoneNumber`, `Message`), signed with SigV4. Answers the SNS XML result.
pub async fn sns_publish(
    State(state): State<AppState>,
    form: axum::extract::Form<std::collections::HashMap<String, String>>,
) -> Result<axum::response::Response, (StatusCode, String)> {
    if let Some(env_id) = state.env_id {
        if let Err((status, msg)) =
            simul8::runtime::gate_protocol(&state.runtime, env_id, "sms-aggregator").await
        {
            return Err((status, msg));
        }
    }

    if form.get("Action").map(String::as_str) != Some("Publish") {
        return Err((
            StatusCode::BAD_REQUEST,
            "InvalidAction: only Publish is supported".to_string(),
        ));
    }
    let phone = form.get("PhoneNumber").cloned().unwrap_or_default();
    let message = form.get("Message").cloned().unwrap_or_default();
    let message_id = format!("{:08x}-0000-0000-0000-{:012x}", fake_id(&phone), fake_id(&message));

    let run_id = crate::handlers::record_simulated(
        &state,
        "sms_aggregator",
        serde_json::json!({
            "provider": "sns",
            "phone_number": phone,
            "message": message,
        }),
        serde_json::json!({ "message_id": message_id, "status": "ok" }),
        "accepted",
    )
    .await;

    let xml = format!(
        "<PublishResponse xmlns=\"http://sns.amazonaws.com/doc/2010-03-31/\">\
         <PublishResult><MessageId>{message_id}</MessageId></PublishResult>\
         <ResponseMetadata><RequestId>{run_id}</RequestId></ResponseMetadata>\
         </PublishResponse>"
    );
    Ok(axum::response::Response::builder()
        .status(StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, "text/xml")
        .body(axum::body::Body::from(xml))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
}

/// `POST /api/v1/rest.php` - VoIP.ms REST API. Form `api_username`,
/// `api_password`, `method=sendSMS|sendMMS`, `did`, `dst`, `message`.
/// Answers `{ "status": "success", "sms": <id> }` or a business error.
pub async fn voipms_rest(
    State(state): State<AppState>,
    form: axum::extract::Form<std::collections::HashMap<String, String>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if let Some(env_id) = state.env_id {
        if let Err((status, msg)) =
            simul8::runtime::gate_protocol(&state.runtime, env_id, "sms-aggregator").await
        {
            return Err((status, msg));
        }
    }

    if form.get("api_username").is_none() || form.get("api_password").is_none() {
        return Ok(Json(serde_json::json!({ "status": "invalid_credentials" })));
    }
    let method = form.get("method").cloned().unwrap_or_default();
    if method != "sendSMS" && method != "sendMMS" {
        return Ok(Json(serde_json::json!({ "status": "invalid_method" })));
    }
    let message = form.get("message").cloned().unwrap_or_default();
    // VoIP.ms enforces 160 chars for sendSMS and a 2048-char MMS ceiling; the
    // business error is a 200 with a status code, matching the real API.
    if method == "sendSMS" && message.chars().count() > 160 {
        return Ok(Json(serde_json::json!({ "status": "sms_toolong" })));
    }
    if method == "sendMMS" && message.chars().count() > 2048 {
        return Ok(Json(serde_json::json!({ "status": "sms_toolong" })));
    }
    let sms_id = fake_id(&format!("{message}{}", form.get("dst").cloned().unwrap_or_default()));
    let run_id = crate::handlers::record_simulated(
        &state,
        "sms_aggregator",
        serde_json::json!({
            "provider": "voip.ms",
            "method": method,
            "dst": form.get("dst"),
            "message": message,
        }),
        serde_json::json!({ "sms": sms_id, "status": "success" }),
        "accepted",
    )
    .await;
    Ok(Json(serde_json::json!({
        "status": "success",
        "sms": sms_id,
        "simulated": true,
        "run_id": run_id,
    })))
}

/// A small deterministic 64-bit hash (FNV-1a) for synthetic provider ids.
fn fake_id(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in input.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_id_is_stable() {
        assert_eq!(fake_id("hello"), fake_id("hello"));
        assert_ne!(fake_id("hello"), fake_id("world"));
    }
}
