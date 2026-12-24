# Simul8:Mobile

**Website: [simul8.sentin8.dev](https://simul8.sentin8.dev/)** - the product pages, the per-service design of record, and the security model.

The GSM modem, SMSC and SMS aggregator simulator (COMM-1..3).

## 1. Summary

Simul8:Mobile serves the outside-world protocols an environment needs for SMS
delivery, without a real modem or a provider account:

- the **AT-command bridge** on a TCP listener - the exact command set
  `sentin8:sms` drives in PDU mode;
- the **SMSC** - SMS-STATUS-REPORT generation and inbound SMS-DELIVER into the
  modem's SIM store;
- the **SMS aggregator HTTP endpoints** (Twilio, AWS SNS, VoIP.ms) at the
  providers' own paths.

## 2. Motivation

`sentin8:sms` had a test-only `FakeModem` implementing the modem transport
trait in a test file; `sentin8:post` had real Twilio/SNS/VoIP.ms adapters with
no way to exercise them without the provider. Both are outside-world concerns
that belong in one place, driveable by an operator.

## 3. Architecture & High-Level Design

```mermaid
graph TD
    SMS["sentin8:sms (unchanged TcpTransport)"] -->|"AT commands to tcp_addr"| BR["AT bridge (TCP listener)"]
    BR --> MODEM["deterministic Modem state machine"]
    MODEM --> SIM[("SIM SMS storage")]
    POST["sentin8:post (unchanged HTTP adapter)"] -->|"provider API path"| AGG["aggregator HTTP endpoints"]
    BR --> RUN[("run log + audit")]
    AGG --> RUN
    OP["operator console / Dash"] --> MGMT["shared management surface"]
    MGMT --> RUN
```

## 4. Key Traits and Data Structures

- **`Modem`**: the deterministic AT state machine (SIM readiness, storage,
  message reference, registration, signal). Pure - no I/O, no clock, no
  randomness.
- **`SmsStore`**: the SIM's stored messages, read by `AT+CMGR` / `AT+CMGL=4`
  and removed by `AT+CMGD`.
- **PDU encoders**: `build_deliver_pdu` / `build_status_report_pdu` produce
  the exact 3GPP TS 23.040 hex the `sentin8:sms` decoder reads.

## 5. Rationale, Trade-offs, and Alternatives

- **Why a raw TCP listener beside the HTTP service**: a modem is a byte stream
  (the AT protocol), not an HTTP API. `sentin8:sms`'s `TcpTransport` already
  dials a `host:port`.
- **Why the aggregator endpoints at the providers' own paths**: `sentin8:post`
  calls `api.twilio.com`, `sns.{region}.amazonaws.com`, and `voip.ms`; serving
  those paths lets a sandbox environment's name resolution point the unchanged
  adapter at the simulator.
- **Rejected: a Simul8-specific "send SMS" API**: a consuming service would
  have to change its adapter and hold a Simul8 dependency - the opposite of the
  external-party rule.

## 6. Internal Implementation & Invariants

- The AT bridge answers only the PDU-mode command set and refuses anything
  else with `ERROR`.
- Every aggregator endpoint authenticates the way the provider does (Basic
  auth, form credentials), never a Simul8 workload identity.
- Every interaction is recorded in the family run log and audit journal.

## 7. Unresolved Questions / Future Designs

- Multi-SIM (one modem per seeded SIM) and the carrier roaming/rejection
  scenes land with the mobile-network scenario layer.

## Documentation map

`README.md`, `DESIGN.md`, `BUSINESS.md`. Design of record:
`../design/sentin8-simul8-simulators-design.md` §2.1 COMM-1..3.
