// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Simul8:Mobile
// SPDX-License-Identifier: Apache-2.0

//! OpenAPI spec for Simul8:Mobile.

use utoipa::OpenApi;

/// OpenAPI spec for the Simul8:Mobile simulator.
#[derive(OpenApi)]
#[openapi(
    info(title = "Simul8:Mobile", version = "1.0.0"),
    paths(crate::handlers::health),
    tags(
        (name = "mobile", description = "GSM modem AT bridge, SMSC and SMS aggregators"),
        (name = "health", description = "Liveness"),
    )
)]
pub struct MobileOpenApi;

/// Serialize the OpenAPI document for the registration dump.
pub fn dump() -> serde_json::Value {
    use utoipa::OpenApi as _;
    serde_json::to_value(MobileOpenApi::openapi()).unwrap_or(serde_json::Value::Null)
}
