# Simul8:Mobile - Detailed Design Document

> Wire-level design of the GSM modem, SMSC and SMS aggregator simulator. For
> the overview read `README.md`; business functionality `BUSINESS.md`. Design
> of record: `../../design/sentin8-simul8-simulators-design.md` §2.1 COMM-1..3.

## 1. Scope & Context

**Owns** the outside-world protocol of COMM-1..3:

- COMM-1: the GSM modem AT bridge on a TCP listener (`at_bridge`, `bridge`).
- COMM-2: the SMSC - SMS-STATUS-REPORT generation and inbound SMS-DELIVER.
- COMM-3: the SMS aggregator HTTP endpoints at the providers' own paths
  (`aggregators`).

**Does NOT own**: message content/templates/channel selection (Sentin8:Post),
the SMS queue/worker (Sentin8:SMS), the SMS database, identity, or any live
traffic.

```mermaid
graph TD
    subgraph MOBILE["simul8:mobile (schema mobile)"]
        BR["at_bridge: Modem state machine"]
        TCP["bridge: TCP AT listener"]
        AGG["aggregators: Twilio / SNS / VoIP.ms paths"]
        MGMT["shared management (runtime)"]
    end
    SMS["sentin8:sms TcpTransport"] -->|"ATE0..AT+CMGD over TCP"| TCP --> BR
    POST["sentin8:post HTTP adapter"] -->|"provider API path"| AGG
    BR --> DB[("mobile.runs")]
    AGG --> DB
    MGMT --> DB
```

## 2. Runtime Architecture

Boot on `sentin8-shell`; `build_state` builds the shared
`simul8::runtime::SimulatorState` for the mobile family plus the modem
(`Modem::with_sim`, seeded SMSC/MSISDN from `SIMUL8_MOBILE_SMSC` /
`SIMUL8_MOBILE_MSISDN`), reads the environment from `SIMUL8_MOBILE_ENV_ID`,
and spawns the AT listener on `SIMUL8_MOBILE_AT_ADDR` when set.

## 3. Data Model

Schema `mobile`, database `simul8`, role `simul8_mobile_service`
(`bypass_rls: false`): `simulators`, `scenarios`, `runs`, `seeds`, plus the
producer `outbox` and `audit_journal` - every tenant table `ENABLE` +
`FORCE ROW LEVEL SECURITY`.

## 4. API Surface

| Group | Path | Who calls it | Auth |
|---|---|---|---|
| AT bridge | TCP listener on `SIMUL8_MOBILE_AT_ADDR` | `sentin8:sms` `TcpTransport` at the modem's `tcp_addr` | none (a raw AT bridge) |
| Aggregators | `POST /2010-04-01/Accounts/{account_sid}/Messages.json` | Twilio adapter | Basic auth (Twilio) |
| Aggregators | `POST /aws-sns/` | AWS SNS adapter | SigV4 |
| Aggregators | `POST /api/v1/rest.php` | VoIP.ms adapter | form `api_username`/`api_password` |
| Simulator helper | `POST /v1/at/command` | operator console / tests | management |
| Simulator helper | `POST /v1/inbound/sms` | operator console / tests | management |
| Simulator helper | `POST /v1/deliveries` | operator console / tests | management |
| Health | `GET /v1/health` | fleet probe | none |
| Management | `/v1/simulators`, `/v1/scenarios`, `/v1/runs`, `/v1/reset`, `/v1/admin/*` | operator console, Dash | `simul8:mobile:simulator:{read,write}` |

The AT command set answered: `ATE0`, `AT`, `ATQ`, `AT+CMEE=1`, `AT+GMGF=0`,
`AT+CSCS="GSM"`, `AT+CPIN?`, `AT+CPIN=<pin>`, `AT+CSQ`, `AT+CREG?`, `AT+CNUM`,
`AT+CNMI`, `AT+CPMS`, `AT+CMGS=<len>` (`>` prompt then PDU + Ctrl-Z),
`AT+CMGR=<index>`, `AT+CMGL=4`, `AT+CMGD=<index>`.

## 5. Cross-Cutting Concerns

- The AT bridge is a byte stream: the operator configures `tcp_addr`, no
  Simul8 SDK or API on the consuming side.
- Aggregator endpoints answer in the provider's own JSON/XML and error status.
- Every interaction is recorded (`record_simulated`) and journaled.

## 6. Failure Modes & Recovery

| Failure | Behaviour |
|---|---|
| Bind failure on the AT address | logged; HTTP management surface still serves |
| Unknown AT command | `ERROR` |
| Unknown SIM index on `AT+CMGR` | `+CMS ERROR: 321` |
| Missing Twilio Basic auth | 401 (same class as the real provider) |
| VoIP.ms bad credentials | `{ "status": "invalid_credentials" }` (HTTP 200, like the real API) |
| `sentin8:sms` disconnects | session ends; the modem state persists in memory |

## 7. Concurrency & Performance Model

The modem is `Arc<tokio::sync::Mutex<Modem>>` - one connection serialises
commands, matching a real modem's single AT channel.

## 8. Invariants, Insecure-Defaults Rejected, Unsafe Rationale

- The modem state machine is deterministic (no wall clock, no randomness).
- The SIM storage index is monotonic per session.
- No `unsafe` code.

## 9. Testing Strategy

- Unit: the AT command replies, the `+CMGS` prompt flow, the `+CMTI`/`+CDSI`
  URCs, `AT+CMGR`/`AT+CMGL=4`/`AT+CMGD`, the PDU encoders' shape.
- Integration: the TCP bridge against the initialize sequence.
- E2E: `sentin8:sms` against the bridge (in the platform suite).

## 10. Open Questions

- Multi-SIM and carrier roaming/rejection scenes.
