# Simul8:Mobile - the GSM modem and SMS aggregator outside world

The outside-world protocols an environment needs for SMS delivery, without a
real modem or a provider account.

## What it stands in for

- **The AT-command bridge** on a TCP listener - the exact command set the
  platform's SMS service drives in PDU mode: `ATE0`, `ATQ`, `AT+CMEE=1`,
  `AT+CMGF=0`, `AT+CSCS`, `AT+CPIN?`, `AT+CNMI`, `AT+CPMS`, `AT+CSQ`,
  `AT+CREG?`, `AT+CNUM`, `AT+CMGS` with its `>` prompt and Ctrl-Z, `AT+CMGR`,
  `AT+CMGL=4`, `AT+CMGD`
- **The SMSC** - SMS-DELIVER and SMS-STATUS-REPORT PDU encoding, the `+CMTI`
  and `+CDSI` unsolicited notifications into the modem's SIM store
- **The SMS aggregator endpoints** - Twilio `Messages.json`, AWS SNS
  `Publish`, VoIP.ms `rest.php`, at the providers' own paths

## How an environment adopts it

An environment points an SMS gateway row (`post.gateways`) at the simulator's
endpoint, or a modem row whose `tcp_addr` is the simulator's AT listener. The
consuming service's adapter is unchanged.

## What it guarantees

Everything is deterministic: a scene names the response, and the same request
yields the same bytes - the same PDU, the same delivery status, the same
aggregator body.

## Full documentation

- [Architecture (DDD)](design)
- [Business rules (BRD)](business)
- [Security](security)
- [Overview (repo README)](/docs/reference/mobile/)
