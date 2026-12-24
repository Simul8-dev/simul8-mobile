# Simul8:Mobile - Business Requirements & Functionality

> Audience: product owners, business analysts, and anyone evaluating what
> Simul8:Mobile **does for the business**. For architecture read `README.md`;
> for wire-level detail read `DESIGN.md`.

## 1. Business Purpose

- Send and receive SMS in a demo or test without a real GSM modem or provider
  account.
- Exercise the platform's SMS delivery, OTP, and inbound-message flows end to
  end.
- Switch the simulated mobile network's behaviour (approve, reject, slow)
  through a deterministic scenario.

## 2. Business Scope (What the Service Provides)

| Capability | What it does |
|---|---|
| GSM modem simulation | Answers the AT command set `sentin8:sms` drives, in PDU mode |
| SMS send acceptance | Accepts a submitted PDU and returns the message reference |
| SMS status reports | Delivers an SMS-STATUS-REPORT for a message reference |
| Inbound SMS | Injects an SMS-DELIVER into the modem's SIM store and emits `+CMTI` |
| SMS aggregator endpoints | Twilio, AWS SNS and VoIP.ms endpoints at the providers' paths |

### What the service does NOT own

| Concern | Owner |
|---|---|
| Message content, templates, channel selection | Sentin8:Post |
| The SMS queue, retries, inbound reassembly | Sentin8:SMS |
| Carrier accounts and SIM provisioning | The operator |
| Identity / authorization | Sentin8:Auth, Shield |

## 3. Business Capabilities

| Area | Business rule |
|---|---|
| Determinism | The same AT sequence always produces the same bytes |
| Provider fidelity | Aggregator endpoints answer the provider's own JSON/XML and error status |
| Recording | Every simulated interaction is recorded and journaled |
| Explicit opt-in | An environment reaches the simulator only by configuring a modem row or a provider row |

## 4. Business Events (Outbound)

| Event | When it fires |
|---|---|
| `simul8:mobile:message:submitted` | An SMS-SUBMIT PDU is accepted |
| `simul8:mobile:message:delivered` | An SMS-STATUS-REPORT marks a message delivered |
| `simul8:mobile:message:received` | An inbound SMS-DELIVER is injected |

## 5. Business Rules & Invariants

1. A scenario is deterministic.
2. The aggregator endpoints authenticate the way the provider does.
3. Every interaction is recorded.
4. The modem state persists for the session; a disconnect does not reset it.

## 6. Target-User Roles & Use Cases

| Persona | What they do with Simul8:Mobile |
|---|---|
| Developer | Points a modem row's `tcp_addr` at the bridge and runs the SMS flow |
| QA | Injects an inbound SMS and asserts the platform received it |
| Operator | Enables the simulator, picks a scenario, reads the message log |

## 7. KPIs / Success Criteria

| KPI | Target |
|---|---|
| `sentin8:sms` compatibility | The initialize sequence and a full send/receive complete against the bridge |
| Determinism | The same input produces the same PDU bytes |

## 8. Dependencies & Reliance on Other Services

| Dependency | For what |
|---|---|
| Sentin8:Auth | Machine credentials, token verification |
| Shield | Authorization decisions |
| Sentin8:Bus | Outbox events |
| Sentin8:Sys | Audit journal ingest |

## 9. Acceptance Criteria

1. `sentin8:sms`'s `TcpTransport` completes the initialize sequence and a send
   against the bridge.
2. An inbound SMS injected through the simulator reaches the SMS service.
3. Twilio/SNS/VoIP.ms adapters in `sentin8:post` receive the providers'
   response shapes.
4. Every interaction is recorded.

## 10. Open Business Questions

- Multi-SIM and carrier roaming/rejection scenes.
