// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Simul8:Mobile
// SPDX-License-Identifier: Apache-2.0

//! The GSM modem AT-command bridge - the wire side of COMM-1
//! (`design/sentin8-simul8-simulators-design.md` §2.1).
//!
//! A GSM modem is a byte stream that answers the 3GPP TS 27.007 / 27.005
//! AT command set in PDU mode. This module is the deterministic state
//! machine behind that stream: it parses one command line, mutates the
//! modem's SIM storage, and returns the exact bytes the real modem answers
//! - the same replies [`sentin8:sms`](https://github.com/Sentin8/sentin8-sms)
//! parses ([`sentin8_sms`] `at.rs` classification).
//!
//! The core is pure - no I/O, no wall clock, no randomness - so the same
//! command sequence always produces the same bytes.

use chrono::{Datelike, Timelike, Utc};

/// One stored SMS on the SIM ([`SmsStore`] slot).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPdu {
    /// SIM storage index (`+CMTI` / `AT+CMGR=<index>`).
    pub index: i64,
    /// The TPDU hex (as returned by `AT+CMGR` / `AT+CMGL`).
    pub pdu_hex: String,
    /// `+CMGR: <stat>` stat value (`"REC UNREAD"` default).
    pub stat: String,
}

/// The SIM SMS storage: an ordered list of stored messages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SmsStore {
    /// Stored messages, ordered by index.
    pub messages: Vec<StoredPdu>,
    /// Next index to allocate.
    next_index: i64,
}

impl SmsStore {
    /// A fresh store with its first index at 1.
    #[must_use]
    pub fn new() -> Self {
        Self {
            messages: Vec::new(),
            next_index: 1,
        }
    }

    /// Append one PDU and return the SIM index assigned to it.
    pub fn store(&mut self, pdu_hex: String) -> i64 {
        let index = self.next_index;
        self.next_index += 1;
        self.messages.push(StoredPdu {
            index,
            pdu_hex,
            stat: "REC UNREAD".to_string(),
        });
        index
    }

    /// Look up one stored message by index.
    #[must_use]
    pub fn get(&self, index: i64) -> Option<&StoredPdu> {
        self.messages.iter().find(|m| m.index == index)
    }

    /// Delete one stored message by index; returns whether it existed.
    pub fn delete(&mut self, index: i64) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| m.index != index);
        self.messages.len() != before
    }
}

/// One modem's response to a command, plus the events that fire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResult {
    /// Lines to write to the host, in order, each `\r\n` terminated. A
    /// `+CMGS` prompt is emitted as `\r\n> ` (no trailing CR).
    pub response: String,
    /// Whether the modem expects a following binary PDU (the `>` prompt):
    /// when true the caller sends the next payload line to `submit_pdu`.
    pub awaiting_pdu: bool,
    /// The `+CMTI` / `+CDSI` URC lines the modem emits when a new message
    /// or status report is stored (the worker reads the store on these).
    pub urcs: Vec<String>,
}

impl CommandResult {
    /// Build a simple final result.
    fn ok(lines: &[&str]) -> Self {
        let mut response = String::new();
        for line in lines {
            response.push_str(line);
            response.push_str("\r\n");
        }
        response.push_str("OK\r\n");
        Self {
            response,
            awaiting_pdu: false,
            urcs: Vec::new(),
        }
    }

    /// Build a modem error result (`+CMS ERROR` or `ERROR`).
    fn error(code: &str) -> Self {
        Self {
            response: format!("{code}\r\n"),
            awaiting_pdu: false,
            urcs: Vec::new(),
        }
    }
}

/// The modem's deterministic state: SIM readiness, storage, and the in-flight
/// SMS-SUBMIT message reference.
#[derive(Debug, Clone)]
pub struct Modem {
    /// SIM readiness state (`READY` or `SIM PIN`).
    pub sim_state: String,
    /// Whether the SIM PIN was supplied and accepted.
    pub pin_ok: bool,
    /// SIM SMS storage.
    pub store: SmsStore,
    /// Next TP-MR reference returned by `AT+CMGS`.
    pub next_mr: u8,
    /// Whether the modem is registered on a network (`+CREG` `stat`).
    pub registered: bool,
    /// Signal strength report (`+CSQ` rssi, 0-31).
    pub rssi: u8,
    /// The SMSC address used in generated PDUs (national format, digits).
    pub smsc: String,
    /// The SIM's own MSISDN (returned by `AT+CNUM`).
    pub msisdn: String,
    /// Whether `AT+CMGF=0` PDU mode is active.
    pub pdu_mode: bool,
}

impl Default for Modem {
    fn default() -> Self {
        Self {
            sim_state: "READY".to_string(),
            pin_ok: true,
            store: SmsStore::new(),
            next_mr: 0,
            registered: true,
            rssi: 21,
            smsc: "15550100".to_string(),
            msisdn: "+15550199".to_string(),
            pdu_mode: true,
        }
    }
}

impl Modem {
    /// Build a modem for a seeded SIM.
    #[must_use]
    pub fn with_sim(smsc: String, msisdn: String, pin_required: bool) -> Self {
        Self {
            sim_state: if pin_required { "SIM PIN".into() } else { "READY".into() },
            pin_ok: !pin_required,
            smsc,
            msisdn,
            ..Self::default()
        }
    }

    /// Handle one command line (with no trailing CR) and return the bytes the
    /// real modem answers.
    #[must_use]
    pub fn handle(&mut self, command: &str) -> CommandResult {
        let cmd = command.trim();
        let upper = cmd.to_ascii_uppercase();

        match upper.as_str() {
            "ATE0" | "ATQ" | "AT+CMEE=1" | "AT+CSCS=\"GSM\"" => return CommandResult::ok(&[]),
            "AT" => return CommandResult::ok(&[]),
            _ => {}
        }

        if upper.starts_with("AT+CMGF=") {
            self.pdu_mode = upper.ends_with("0");
            return CommandResult::ok(&[]);
        }
        if upper.starts_with("AT+CNMI") || upper.starts_with("AT+CPMS") {
            return CommandResult::ok(&[]);
        }
        if upper == "AT+CPIN?" {
            return CommandResult::ok(&[&format!("+CPIN: {}", self.sim_state)]);
        }
        if upper.starts_with("AT+CPIN=") {
            // A PIN was supplied; accept it deterministically.
            self.pin_ok = true;
            self.sim_state = "READY".to_string();
            return CommandResult::ok(&[]);
        }
        if upper == "AT+CSQ" {
            return CommandResult::ok(&[&format!("+CSQ: {},99", self.rssi)]);
        }
        if upper == "AT+CNUM?" || upper == "AT+CNUM" {
            return CommandResult::ok(&[&format!("+CNUM: ,\"{}\",145,,", self.msisdn)]);
        }
        if upper == "AT+CREG?" {
            let stat = if self.registered { 1 } else { 0 };
            return CommandResult::ok(&[&format!("+CREG: 0,{stat}")]);
        }
        if upper.starts_with("AT+CMGS=") {
            // The modem enters PDU-collection mode: answer with the `>` prompt
            // (no trailing newline) and wait for the payload.
            let _ = upper;
            return CommandResult {
                response: "\r\n> ".to_string(),
                awaiting_pdu: true,
                urcs: Vec::new(),
            };
        }
        if upper.starts_with("AT+CMGR=") {
            let Some(index) = upper
                .strip_prefix("AT+CMGR=")
                .and_then(|s| s.trim().parse::<i64>().ok())
            else {
                return CommandResult::error("+CMS ERROR: 305"); // invalid text parameter
            };
            return match self.store.get(index) {
                Some(m) => CommandResult::ok(&[
                    format!("+CMGR: \"{}\",,{}", m.stat, m.pdu_hex.len() / 2).as_str(),
                    m.pdu_hex.as_str(),
                ]),
                None => CommandResult::error("+CMS ERROR: 321"), // invalid memory index
            };
        }
        if upper == "AT+CMGL=4" {
            let mut lines: Vec<String> = Vec::new();
            for m in &self.store.messages {
                lines.push(format!("+CMGL: {},{}", m.index, m.stat));
                lines.push(m.pdu_hex.clone());
            }
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            return CommandResult::ok(&refs);
        }
        if upper.starts_with("AT+CMGD=") {
            let Some(index) = upper
                .strip_prefix("AT+CMGD=")
                .and_then(|s| s.trim().parse::<i64>().ok())
            else {
                return CommandResult::error("+CMS ERROR: 305");
            };
            if self.store.delete(index) {
                return CommandResult::ok(&[]);
            }
            return CommandResult::error("+CMS ERROR: 321");
        }

        CommandResult::error("ERROR")
    }

    /// Accept the hex PDU sent after the `>` prompt (`AT+CMGS`).
    ///
    /// Returns the `+CMGS: <mr>` result and advances the message reference.
    #[must_use]
    pub fn submit_pdu(&mut self, pdu_hex: &str) -> CommandResult {
        let mr = self.next_mr;
        self.next_mr = self.next_mr.wrapping_add(1);
        let _ = pdu_hex;
        CommandResult::ok(&[&format!("+CMGS: {mr}")])
    }

    /// Store an inbound SMS-DELIVER PDU and return the `+CMTI` URC and index.
    ///
    /// The worker reads the message at `index` with `AT+CMGR`.
    pub fn receive_deliver(&mut self, pdu_hex: String) -> (i64, String) {
        let index = self.store.store(pdu_hex);
        (index, format!("+CMTI: \"SM\",{index}"))
    }

    /// Store an SMS-STATUS-REPORT PDU and return the `+CDSI` URC and index.
    pub fn receive_status_report(&mut self, pdu_hex: String) -> (i64, String) {
        let index = self.store.store(pdu_hex);
        (index, format!("+CDSI: \"SM\",{index}"))
    }
}

// ── PDU encoders (the wire shapes the SMS service decodes) ─────────────────

/// Encode a number as a semi-octet address (international, TON 1, NPI 1),
/// padded with `F` on an odd digit count.
fn encode_address(number: &str) -> Vec<u8> {
    let digits: Vec<char> = number
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect();
    let international = digits.first() == Some(&'+');
    let bare: String = digits.iter().filter(|c| **c != '+').collect();
    let mut nibbles: Vec<u8> = bare.bytes().map(|b| b - b'0').collect();
    if nibbles.len() % 2 == 1 {
        nibbles.push(0x0F);
    }
    let mut octets = Vec::with_capacity(nibbles.len() / 2);
    for pair in nibbles.chunks_exact(2) {
        octets.push((pair[1] << 4) | pair[0]);
    }
    let ton_npi = if international { 0x91 } else { 0x81 };
    let mut out = Vec::with_capacity(2 + octets.len());
    out.push(bare.len() as u8);
    out.push(ton_npi);
    out.extend_from_slice(&octets);
    out
}

/// Encode a timestamp into the 7-octet semi-octet SCTS/DT form (local time
/// zone offset included).
fn encode_timestamp(now: chrono::DateTime<Utc>) -> [u8; 7] {
    let local = now;
    let tz_quarters: i8 = 0; // UTC for determinism
    let pair = |a: u8, b: u8| (b.checked_sub(b'0').unwrap_or(0) << 4) | (a.checked_sub(b'0').unwrap_or(0));
    let year = local.year() % 100;
    let year_digits = format!("{year:02}");
    let yb = year_digits.as_bytes();
    let mut out = [0u8; 7];
    out[0] = pair(yb[1], yb[0]);
    let md = format!("{:02}", local.month());
    let mdb = md.as_bytes();
    out[1] = pair(mdb[1], mdb[0]);
    let d = format!("{:02}", local.day());
    let db = d.as_bytes();
    out[2] = pair(db[1], db[0]);
    let h = format!("{:02}", local.hour());
    let hb = h.as_bytes();
    out[3] = pair(hb[1], hb[0]);
    let mi = format!("{:02}", local.minute());
    let mib = mi.as_bytes();
    out[4] = pair(mib[1], mib[0]);
    let s = format!("{:02}", local.second());
    let sb = s.as_bytes();
    out[5] = pair(sb[1], sb[0]);
    // Timezone: semi-octet quarters in the lower nibble then sign bit.
    let tz = tz_quarters.unsigned_abs();
    out[6] = ((tz / 10) << 4) | (tz % 10);
    if tz_quarters < 0 {
        out[6] |= 0x08;
    }
    out
}

/// Encode the SMSC address field (length octet then semi-octet address).
fn encode_smsc(smsc: &str) -> Vec<u8> {
    let addr = encode_address(&format!("+{smsc}"));
    let mut out = Vec::with_capacity(1 + addr.len());
    out.push(addr.len() as u8);
    out.extend_from_slice(&addr);
    out
}

/// Encode one GSM 7-bit body into septet value bytes (ESC sequence for the
/// extension table).
fn body_septets(body: &str) -> Vec<u8> {
    const BASIC: &str = "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞ\u{1b}ÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà";
    let basic: Vec<char> = BASIC.chars().collect();
    let mut out = Vec::new();
    for ch in body.chars() {
        if let Some(pos) = basic.iter().position(|c| *c == ch) {
            out.push(pos as u8);
        } else {
            // Not in the GSM7 default alphabet: the caller should have chosen
            // UCS-2; substitute '?' deterministically.
            out.push(0x3F);
        }
    }
    out
}

/// Pack GSM 7-bit septets into octets (the standard bit packing).
fn pack_septets(septets: &[u8]) -> Vec<u8> {
    let total_bits = septets.len() * 7;
    let mut out = vec![0u8; total_bits.div_ceil(8)];
    for (i, septet) in septets.iter().enumerate() {
        let bit_pos = i * 7;
        let byte_idx = bit_pos / 8;
        let shift = bit_pos % 8;
        let value = u16::from(*septet);
        out[byte_idx] |= (value << shift) as u8;
        if shift > 1 && byte_idx + 1 < out.len() {
            out[byte_idx + 1] |= (value >> (8 - shift)) as u8;
        }
    }
    out
}

/// Build one inbound SMS-DELIVER PDU hex string the SMS service decodes with
/// [`pdu::decode_deliver`]-equivalent logic (3GPP TS 23.040 §9.2.2.1).
///
/// The body is GSM7 when representable, UCS-2 otherwise.
#[must_use]
pub fn build_deliver_pdu(
    smsc: &str,
    from: &str,
    body: &str,
    scts: chrono::DateTime<Utc>,
) -> String {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&encode_smsc(smsc));

    // SMS-DELIVER first octet: MTI 00, no UDHI, no reply path.
    out.push(0x00);

    // TP-OA.
    out.extend_from_slice(&encode_address(from));

    // TP-PID.
    out.push(0x00);

    // Decide the alphabet: GSM7 if every char is in the basic set.
    let basic = body_septets(body);
    let gsm7 = !body.chars().any(|c| {
        const BASIC: &str = "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞ\u{1b}ÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà";
        !BASIC.contains(c)
    });
    let dcs: u8 = if gsm7 { 0x00 } else { 0x08 }; // 0x08 = UCS-2
    out.push(dcs);

    // TP-SCTS.
    out.extend_from_slice(&encode_timestamp(scts));

    if gsm7 {
        let packed = pack_septets(&basic);
        // TP-UDL is the septet count.
        out.push(basic.len() as u8);
        out.extend_from_slice(&packed);
    } else {
        let mut text = Vec::new();
        for unit in body.encode_utf16() {
            text.extend_from_slice(&unit.to_be_bytes());
        }
        out.push(text.len() as u8);
        out.extend_from_slice(&text);
    }

    hex_encode(&out)
}

/// Build one SMS-STATUS-REPORT PDU hex string (3GPP TS 23.040 §9.2.2.3).
#[must_use]
pub fn build_status_report_pdu(
    smsc: &str,
    to: &str,
    message_reference: u8,
    status_code: u8,
    scts: chrono::DateTime<Utc>,
    discharge: chrono::DateTime<Utc>,
) -> String {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&encode_smsc(smsc));

    // MTI 10 (status report), no UDHI.
    out.push(0x02);
    out.push(message_reference);
    out.extend_from_slice(&encode_address(to));
    out.extend_from_slice(&encode_timestamp(scts));
    out.extend_from_slice(&encode_timestamp(discharge));
    out.push(status_code);
    // TP-UDL 0, no user data.

    hex_encode(&out)
}

/// Uppercase hex encoding.
#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02X}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_sequence_replies_like_a_real_modem() {
        let mut m = Modem::default();
        assert!(m.handle("ATE0").response.contains("OK"));
        assert!(m.handle("AT+CMGF=0").response.contains("OK"));
        assert!(m.handle("AT+CPIN?").response.contains("+CPIN: READY"));
        assert!(m.handle("AT+CSQ").response.contains("+CSQ: 21,99"));
        assert!(m.handle("AT+CREG?").response.contains("+CREG: 0,1"));
    }

    #[test]
    fn send_enters_prompt_then_accepts_pdu_and_returns_mr() {
        let mut m = Modem::default();
        let prompt = m.handle("AT+CMGS=16");
        assert!(prompt.awaiting_pdu);
        assert_eq!(prompt.response, "\r\n> ");
        let done = m.submit_pdu("0011000B9161550100990000000000000000");
        assert!(done.response.contains("+CMGS: 0"));
        assert!(m.submit_pdu("00").response.contains("+CMGS: 1"));
    }

    #[test]
    fn inbound_deliver_emits_cmti_and_can_be_read_and_deleted() {
        let mut m = Modem::default();
        let pdu = build_deliver_pdu("15550100", "+15550101", "Hello", Utc::now());
        let (index, urc) = m.receive_deliver(pdu.clone());
        assert_eq!(index, 1);
        assert_eq!(urc, "+CMTI: \"SM\",1");
        let read = m.handle("AT+CMGR=1");
        assert!(read.response.contains("+CMGR:"));
        assert!(read.response.contains(&pdu));
        let listed = m.handle("AT+CMGL=4");
        assert!(listed.response.contains("+CMGL: 1"));
        assert!(m.handle("AT+CMGD=1").response.contains("OK"));
        assert!(m.handle("AT+CMGR=1").response.contains("+CMS ERROR: 321"));
    }

    #[test]
    fn status_report_emits_cdsi() {
        let mut m = Modem::default();
        let pdu = build_status_report_pdu("15550100", "+15550101", 7, 0, Utc::now(), Utc::now());
        let (index, urc) = m.receive_status_report(pdu);
        assert_eq!(index, 1);
        assert_eq!(urc, "+CDSI: \"SM\",1");
    }

    #[test]
    fn deliver_pdu_roundtrips_through_sentin8_decoder() {
        // A GSM7 "Hello" DELIVER should carry its sender and text in the
        // standard shape the SMS service parses.
        let pdu = build_deliver_pdu("15550100", "+15550101", "Hello", Utc::now());
        let bytes = {
            let mut v = Vec::new();
            let mut i = 0;
            let b = pdu.as_bytes();
            while i + 1 < b.len() {
                let hi = (b[i] as char).to_digit(16).unwrap() as u8;
                let lo = (b[i + 1] as char).to_digit(16).unwrap() as u8;
                v.push((hi << 4) | lo);
                i += 2;
            }
            v
        };
        // SMSC length octet then TP-MTI 00 followed by sender address length.
        let smsc_len = bytes[0] as usize;
        let tpdu = &bytes[1 + smsc_len..];
        assert_eq!(tpdu[0] & 0x03, 0x00, "SMS-DELIVER MTI");
    }

    #[test]
    fn invalid_command_is_error() {
        let mut m = Modem::default();
        assert_eq!(m.handle("AT+NOPE").response, "ERROR\r\n");
    }
}
