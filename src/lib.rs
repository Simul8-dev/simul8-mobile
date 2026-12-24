// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Simul8:Mobile
// SPDX-License-Identifier: Apache-2.0

//! # Simul8:Mobile - the GSM modem, SMSC and SMS aggregator simulator
//!
//! Owns the outside-world protocol of COMM-1..3 (design of record §2.1):
//!
//! - **COMM-1**: the GSM modem AT bridge on a TCP listener (the exact command
//!   set `sentin8:sms` drives in PDU mode).
//! - **COMM-2**: the SMSC - SMS-STATUS-REPORT generation and inbound
//!   SMS-DELIVER into the modem's SIM store.
//! - **COMM-3**: the SMS aggregator HTTP endpoints (Twilio, AWS SNS, VoIP.ms)
//!   at the providers' own paths.
//!
//! The extension's external-party rule holds: no consuming service imports
//! this crate or calls its management API. A sandbox environment's provider
//! configuration (a modem row's `tcp_addr`, or a `post.gateways` row pointing
//! at the aggregator endpoint) resolves to this simulator.
//!
//! Design reference: `simul8/DESIGN.md` and
//! `../design/sentin8-simul8-simulators-design.md` §2.1, §4.

#![deny(missing_docs)]
#![forbid(unsafe_code)]

/// The SMS aggregator HTTP endpoints (COMM-3).
pub mod aggregators;
/// The deterministic AT-command modem state machine and PDU encoders.
pub mod at_bridge;
/// The TCP AT bridge listener (COMM-1).
pub mod bridge;
/// HTTP handlers: the management surface helpers and simulator endpoints.
pub mod handlers;
/// OpenAPI spec assembly.
pub mod openapi;
/// Service self-registration declarations.
pub mod registration;
/// Axum state construction and the router.
pub mod server;
