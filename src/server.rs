// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Simul8:Mobile
// SPDX-License-Identifier: Apache-2.0

//! Axum state and router for Simul8:Mobile (`simul8/DESIGN.md` §2.1).

use std::collections::HashMap;
use std::sync::Arc;

use axum::routing::{get, post};

use crate::handlers::AppState;

/// The simulator ids this family owns.
pub const SIMULATORS: &[&str] = &["gsm-modem", "smsc", "sms-aggregator"];

/// The schema this family owns.
pub const SCHEMA: &str = "mobile";

/// Build the service state.
///
/// # Errors
///
/// Returns the error from any boot step the shell surfaces.
pub async fn build_state(core: sentin8::shell::ServiceCore) -> anyhow::Result<AppState> {
    let workload_registry =
        match sentin8::auth::workload_registry::WorkloadMap::boot_load("simul8:mobile").await {
            Ok(map) => map,
            Err(e) => {
                tracing::warn!(error = %e, "simul8-mobile: workload registry unavailable at boot");
                sentin8::auth::workload_registry::WorkloadMap::boot_load_empty("simul8:mobile")
            }
        };

    let runtime = simul8::runtime::SimulatorState {
        config: Arc::new(simul8::runtime::SimulatorConfig::new(
            "simul8:mobile",
            simul8::contracts::SimulatorFamily::Mobile,
            SIMULATORS,
            SCHEMA,
        )
            .declaring(simul8::contracts::ProviderConfigDeclaration {
                provider_kind: "twilio".to_string(),
                config_keys: vec!["account_sid".to_string(), "from".to_string(), "auth_token".to_string()],
                target: "post.gateways.gateway_url".to_string(),
                description: "An SMS gateway row pointing at the simulator Messages.json endpoint".to_string(),
            })
            .declaring(simul8::contracts::ProviderConfigDeclaration {
                provider_kind: "gsm-modem".to_string(),
                config_keys: vec!["tcp_addr".to_string(), "smsc".to_string(), "msisdn".to_string()],
                target: "sms.modems.tcp_addr".to_string(),
                description: "An SMS modem row whose tcp_addr is the simulator AT bridge".to_string(),
            })),
        pool: core.pool.clone(),
        shell_config: core.config.clone(),
        workload_registry,
        policy: core.admin.policy.clone(),
        admin: core.admin.clone(),
        scenarios: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
        opt_ins: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
    };

    // The environment this simulator stands in for (the operator names it at
    // boot: the environment whose provider configuration points at this
    // simulator). When unset the protocol listeners still answer, and an
    // interaction is recorded without a tenant attribution.
    let env_id = std::env::var("SIMUL8_MOBILE_ENV_ID")
        .ok()
        .and_then(|v| uuid::Uuid::parse_str(v.trim()).ok());

    let smsc = std::env::var("SIMUL8_MOBILE_SMSC").unwrap_or_else(|_| "15550100".to_string());
    let msisdn = std::env::var("SIMUL8_MOBILE_MSISDN").unwrap_or_else(|_| "+15550199".to_string());
    let modem = Arc::new(tokio::sync::Mutex::new(
        crate::at_bridge::Modem::with_sim(smsc, msisdn, false),
    ));

    simul8::runtime::boot_load_opt_in(&runtime, env_id).await;

    let state = AppState {
        runtime,
        modem: modem.clone(),
        env_id,
    };

    // The AT bridge listener lives beside the HTTP service (a modem is a byte
    // stream, not HTTP). The address is operator-configured; a bind failure is
    // logged and does not stop the HTTP service.
    if let Some(addr) = std::env::var("SIMUL8_MOBILE_AT_ADDR").ok().filter(|a| !a.trim().is_empty()) {
        crate::bridge::spawn_listener(addr, modem).await;
    }

    Ok(state)
}

/// Add this service's routes onto the shell-provided router.
pub fn routes(router: axum::Router<AppState>) -> axum::Router<AppState> {
    router
        .route("/v1/health", get(crate::handlers::health))
        .route("/v1/at/command", post(crate::handlers::at_command))
        .route("/v1/inbound/sms", post(crate::handlers::inbound_sms))
        .route("/v1/deliveries", post(crate::handlers::delivery_status))
        // SMS aggregator protocol endpoints at the providers' own paths.
        .route(
            "/2010-04-01/Accounts/{account_sid}/Messages.json",
            post(crate::aggregators::twilio_messages),
        )
        .route("/aws-sns/", post(crate::aggregators::sns_publish))
        .route("/api/v1/rest.php", post(crate::aggregators::voipms_rest))
        // Shared management surface (simulators, scenarios, runs, reset,
        // admin pages).
        .merge(simul8::runtime::management_routes(axum::Router::new()))
        .route(
            "/v1/admin/policy-sets",
            get(sentin8::shield::admin::list_policy_sets::<AppState>),
        )
        .route(
            "/v1/admin/policy-sets/{name}",
            get(sentin8::shield::admin::get_policy_set::<AppState>)
                .put(sentin8::shield::admin::put_policy_set::<AppState>)
                .delete(sentin8::shield::admin::delete_policy_set::<AppState>),
        )
        .route(
            "/v1/admin/policy-sets/{name}/test",
            post(sentin8::shield::admin::test_policy_set::<AppState>),
        )
}
