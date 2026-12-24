// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Simul8:Mobile
// SPDX-License-Identifier: Apache-2.0

//! The Simul8:Mobile handlers - the shared management surface plus the
//! simulator protocol helpers (the AT bridge is in `bridge`, the aggregator
//! HTTP endpoints in `aggregators`).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use uuid::Uuid;

/// The shared service state.
#[derive(Clone)]
pub struct AppState {
    /// The shared simulator runtime state.
    pub runtime: simul8::runtime::SimulatorState,
    /// The modem the AT bridge drives.
    pub modem: Arc<tokio::sync::Mutex<crate::at_bridge::Modem>>,
    /// The environment the protocol listeners answer for. A protocol listener
    /// has no tenant header of its own; the operator configures the
    /// environment the simulator stands in for.
    pub env_id: Option<Uuid>,
}

impl sentin8::shield::admin::HasPolicyAdmin for AppState {
    fn policy_admin(&self) -> &sentin8::shield::admin::SharedAdminState {
        &self.runtime.admin
    }
}

impl simul8::runtime::HasSimulatorState for AppState {
    fn simulator_state(&self) -> &simul8::runtime::SimulatorState {
        &self.runtime
    }
}

/// Record one simulated interaction in this family's run log and audit journal.
///
/// The interaction is always recorded - the safety interlock's invariant 3.
/// Returns the run id (or nil when there is no configured environment to
/// attribute it to, or the write fails; a protocol answer is never failed by
/// the record).
pub async fn record_simulated(
    state: &AppState,
    simulator: &str,
    request: serde_json::Value,
    response: serde_json::Value,
    outcome: &str,
) -> Uuid {
    let Some(env_id) = state.env_id else {
        return Uuid::nil();
    };
    match simul8::runtime::record_run(
        &state.runtime,
        env_id,
        simulator,
        None,
        &request,
        &response,
        outcome,
    )
    .await
    {
        Ok(id) => id,
        Err(e) => {
            tracing::warn!(error = ?e, simulator, "simul8-mobile: run record failed");
            Uuid::nil()
        }
    }
}

/// `GET /v1/health` - liveness probe.
#[utoipa::path(get, path = "/v1/health", tag = "health",
    responses((status = 200, description = "Service is alive")))]
pub async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "service": "simul8:mobile",
        "version": sentin8::build_info::id(),
        "build": sentin8::build_info::build_hash(),
    }))
}

/// `POST /v1/at/command` - drive one AT command against the bridge modem and
/// return the exact bytes the real modem answers.
pub async fn at_command(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if let Err((status, msg)) =
        simul8::runtime::gate_protocol(&state.runtime, state.env_id, &headers, "gsm-modem").await
    {
        return Err((status, msg));
    }
    let command = req.get("command").and_then(|c| c.as_str()).unwrap_or("");
    let result = {
        let mut modem = state.modem.lock().await;
        modem.handle(command)
    };
    Ok(Json(serde_json::json!({
        "response": result.response,
        "awaiting_pdu": result.awaiting_pdu,
        "urcs": result.urcs,
        "simulated": true,
    })))
}

/// `POST /v1/inbound/sms` - inject an inbound SMS-DELIVER into the modem's SIM
/// store and return the `+CMTI` URC the SMS worker will see.
pub async fn inbound_sms(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if let Err((status, msg)) =
        simul8::runtime::gate_protocol(&state.runtime, state.env_id, &headers, "smsc").await
    {
        return Err((status, msg));
    }
    let from = req
        .get("from")
        .and_then(|v| v.as_str())
        .ok_or((StatusCode::UNPROCESSABLE_ENTITY, "from is required".to_string()))?;
    let body = req
        .get("body")
        .and_then(|v| v.as_str())
        .ok_or((StatusCode::UNPROCESSABLE_ENTITY, "body is required".to_string()))?;

    let (pdu, index, urc) = {
        let mut modem = state.modem.lock().await;
        let smsc = modem.smsc.clone();
        let pdu = crate::at_bridge::build_deliver_pdu(&smsc, from, body, chrono::Utc::now());
        let (index, urc) = modem.receive_deliver(pdu.clone());
        (pdu, index, urc)
    };

    let run_id = record_simulated(
        &state,
        "sms_inbound",
        serde_json::json!({ "from": from, "body": body }),
        serde_json::json!({ "index": index, "urc": urc }),
        "received",
    )
    .await;

    Ok(Json(serde_json::json!({
        "pdu": pdu,
        "index": index,
        "urc": urc,
        "run_id": run_id,
        "simulated": true,
    })))
}

/// `POST /v1/deliveries` - trigger an SMS-STATUS-REPORT for a delivered
/// message reference (the SMSC side of COMM-2).
pub async fn delivery_status(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if let Err((status, msg)) =
        simul8::runtime::gate_protocol(&state.runtime, state.env_id, &headers, "smsc").await
    {
        return Err((status, msg));
    }
    let to = req
        .get("to")
        .and_then(|v| v.as_str())
        .ok_or((StatusCode::UNPROCESSABLE_ENTITY, "to is required".to_string()))?;
    let mr = req.get("message_reference").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
    let status_code = req.get("status_code").and_then(|v| v.as_u64()).unwrap_or(0) as u8;

    let (pdu, index, urc) = {
        let mut modem = state.modem.lock().await;
        let smsc = modem.smsc.clone();
        let now = chrono::Utc::now();
        let pdu = crate::at_bridge::build_status_report_pdu(&smsc, to, mr, status_code, now, now);
        let (index, urc) = modem.receive_status_report(pdu.clone());
        (pdu, index, urc)
    };

    Ok(Json(serde_json::json!({
        "pdu": pdu,
        "index": index,
        "urc": urc,
        "simulated": true,
    })))
}
