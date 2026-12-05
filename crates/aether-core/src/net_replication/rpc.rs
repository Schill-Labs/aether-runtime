//! Typed RPC registry (`net.rpcs`): every RPC is declared once with its direction, channel
//! guarantee, argument schema, payload and rate limits, and an optional validator. The same
//! registry is loaded on server and clients; anything undeclared, mis-directed, malformed, too
//! large, or too frequent is rejected before game code ever sees it.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

/// Who may call an RPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RpcDirection {
    /// Client calls, server executes.
    ClientToServer,
    /// Server calls one client.
    ServerToClient,
    /// Server calls every client.
    Multicast,
}

/// Delivery guarantee, declared per RPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RpcChannel {
    /// Reliable, in order with every other ordered RPC.
    ReliableOrdered,
    /// Reliable, but independent of ordering (no head-of-line blocking behind other traffic).
    ReliableUnordered,
    /// Fire and forget; may be lost or reordered. Suitable for cosmetic or high-rate calls.
    Unreliable,
}

/// Argument types an RPC payload is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RpcFieldType {
    Bool,
    U8,
    U32,
    I32,
    /// Finite 32-bit float.
    F32,
    /// UTF-8 string, at most 256 bytes.
    Str,
    /// Raw bytes, up to the RPC's payload cap.
    Bytes,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RpcValue {
    Bool(bool),
    U8(u8),
    U32(u32),
    I32(i32),
    F32(f32),
    Str(String),
    Bytes(Vec<u8>),
}

/// Who is calling, for validators.
#[derive(Clone, Copy, Debug)]
pub struct RpcCallContext {
    pub client_id: u32,
    pub entity_id: u32,
    pub privileged: bool,
}

/// Game-supplied check of decoded arguments. `Err` rejects the call with that reason.
pub type RpcValidator = fn(&RpcCallContext, &[RpcValue]) -> Result<(), String>;

#[derive(Clone)]
pub struct RpcDef {
    pub id: u16,
    pub name: String,
    pub direction: RpcDirection,
    pub channel: RpcChannel,
    pub args: Vec<RpcFieldType>,
    pub max_payload: u16,
    /// Calls per second a single client may make (client-to-server only). 0 = unlimited.
    pub max_per_sec: u16,
    pub validator: Option<RpcValidator>,
}

impl fmt::Debug for RpcDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RpcDef")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("direction", &self.direction)
            .field("channel", &self.channel)
            .finish()
    }
}

impl RpcDef {
    pub fn new(
        id: u16,
        name: &str,
        direction: RpcDirection,
        channel: RpcChannel,
        args: Vec<RpcFieldType>,
    ) -> Self {
        Self {
            id,
            name: name.to_string(),
            direction,
            channel,
            args,
            max_payload: 512,
            max_per_sec: 30,
            validator: None,
        }
    }

    pub fn with_validator(mut self, v: RpcValidator) -> Self {
        self.validator = Some(v);
        self
    }

    pub fn with_rate(mut self, per_sec: u16) -> Self {
        self.max_per_sec = per_sec;
        self
    }

    pub fn with_max_payload(mut self, bytes: u16) -> Self {
        self.max_payload = bytes;
        self
    }
}

/// Encode arguments in declaration order.
pub fn encode_args(values: &[RpcValue]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in values {
        match v {
            RpcValue::Bool(b) => out.push(u8::from(*b)),
            RpcValue::U8(x) => out.push(*x),
            RpcValue::U32(x) => out.extend_from_slice(&x.to_le_bytes()),
            RpcValue::I32(x) => out.extend_from_slice(&x.to_le_bytes()),
            RpcValue::F32(x) => out.extend_from_slice(&x.to_le_bytes()),
            RpcValue::Str(s) => {
                let b = s.as_bytes();
                let n = b.len().min(256);
                out.extend_from_slice(&(n as u16).to_le_bytes());
                out.extend_from_slice(&b[..n]);
            }
            RpcValue::Bytes(b) => {
                out.extend_from_slice(&(b.len().min(u16::MAX as usize) as u16).to_le_bytes());
                out.extend_from_slice(&b[..b.len().min(u16::MAX as usize)]);
            }
        }
    }
    out
}

/// Decode and structurally validate `payload` against `schema`. Trailing bytes are an error.
pub fn decode_args(schema: &[RpcFieldType], payload: &[u8]) -> Result<Vec<RpcValue>, String> {
    let mut pos = 0usize;
    let mut out = Vec::with_capacity(schema.len());
    let take = |pos: &mut usize, n: usize| -> Result<&[u8], String> {
        let s = payload
            .get(*pos..*pos + n)
            .ok_or_else(|| "payload shorter than schema".to_string())?;
        *pos += n;
        Ok(s)
    };
    for ty in schema {
        out.push(match ty {
            RpcFieldType::Bool => match take(&mut pos, 1)?[0] {
                0 => RpcValue::Bool(false),
                1 => RpcValue::Bool(true),
                _ => return Err("bool field not 0/1".into()),
            },
            RpcFieldType::U8 => RpcValue::U8(take(&mut pos, 1)?[0]),
            RpcFieldType::U32 => {
                RpcValue::U32(u32::from_le_bytes(take(&mut pos, 4)?.try_into().unwrap()))
            }
            RpcFieldType::I32 => {
                RpcValue::I32(i32::from_le_bytes(take(&mut pos, 4)?.try_into().unwrap()))
            }
            RpcFieldType::F32 => {
                let f = f32::from_le_bytes(take(&mut pos, 4)?.try_into().unwrap());
                if !f.is_finite() {
                    return Err("non-finite float argument".into());
                }
                RpcValue::F32(f)
            }
            RpcFieldType::Str => {
                let n = usize::from(u16::from_le_bytes(take(&mut pos, 2)?.try_into().unwrap()));
                if n > 256 {
                    return Err("string argument too long".into());
                }
                let s = std::str::from_utf8(take(&mut pos, n)?)
                    .map_err(|_| "string argument is not utf-8".to_string())?;
                RpcValue::Str(s.to_string())
            }
            RpcFieldType::Bytes => {
                let n = usize::from(u16::from_le_bytes(take(&mut pos, 2)?.try_into().unwrap()));
                RpcValue::Bytes(take(&mut pos, n)?.to_vec())
            }
        });
    }
    if pos != payload.len() {
        return Err("trailing bytes after arguments".into());
    }
    Ok(out)
}

/// Declared RPCs, shared by server and clients.
#[derive(Clone, Debug, Default)]
pub struct RpcRegistry {
    defs: BTreeMap<u16, RpcDef>,
}

impl RpcRegistry {
    pub fn register(&mut self, def: RpcDef) -> Result<(), String> {
        if self.defs.contains_key(&def.id) {
            return Err(format!("rpc id {} already registered", def.id));
        }
        self.defs.insert(def.id, def);
        Ok(())
    }

    pub fn get(&self, id: u16) -> Option<&RpcDef> {
        self.defs.get(&id)
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// Full inbound check for a call arriving at the server from a client.
    pub fn validate_inbound(
        &self,
        ctx: &RpcCallContext,
        id: u16,
        payload: &[u8],
    ) -> Result<&RpcDef, String> {
        let def = self
            .defs
            .get(&id)
            .ok_or_else(|| format!("unknown rpc {id}"))?;
        if def.direction != RpcDirection::ClientToServer {
            return Err(format!("rpc '{}' is not client-callable", def.name));
        }
        if payload.len() > usize::from(def.max_payload) {
            return Err(format!("rpc '{}' payload too large", def.name));
        }
        let args = decode_args(&def.args, payload)?;
        if let Some(v) = def.validator {
            v(ctx, &args)?;
        }
        Ok(def)
    }

    /// Check for a call the server is about to send.
    pub fn validate_outbound_server(&self, id: u16, payload: &[u8]) -> Result<&RpcDef, String> {
        let def = self
            .defs
            .get(&id)
            .ok_or_else(|| format!("unknown rpc {id}"))?;
        if def.direction == RpcDirection::ClientToServer {
            return Err(format!("rpc '{}' is client-to-server", def.name));
        }
        if payload.len() > usize::from(def.max_payload) {
            return Err(format!("rpc '{}' payload too large", def.name));
        }
        decode_args(&def.args, payload)?;
        Ok(def)
    }
}

/// Deterministic per-(client, rpc) token bucket driven by server ticks, not wall time.
#[derive(Clone, Debug, Default)]
pub struct RpcRateLimiter {
    buckets: HashMap<(u32, u16), (f32, u32)>,
}

impl RpcRateLimiter {
    /// Returns true when the call is allowed at `tick` (60 ticks per second).
    pub fn allow(&mut self, client_id: u32, def: &RpcDef, tick: u32) -> bool {
        if def.max_per_sec == 0 {
            return true;
        }
        let cap = f32::from(def.max_per_sec).max(1.0);
        let entry = self.buckets.entry((client_id, def.id)).or_insert((cap, tick));
        let elapsed = tick.wrapping_sub(entry.1) as f32 / 60.0;
        entry.0 = (entry.0 + elapsed * cap).min(cap);
        entry.1 = tick;
        if entry.0 >= 1.0 {
            entry.0 -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn forget_client(&mut self, client_id: u32) {
        self.buckets.retain(|(c, _), _| *c != client_id);
    }
}

/// A validated call waiting for game code.
#[derive(Clone, Debug, PartialEq)]
pub struct InboundRpc {
    pub client_id: u32,
    pub entity_id: u32,
    pub rpc_id: u16,
    pub args: Vec<RpcValue>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> RpcCallContext {
        RpcCallContext {
            client_id: 1,
            entity_id: 7,
            privileged: false,
        }
    }

    fn emote_validator(_: &RpcCallContext, a: &[RpcValue]) -> Result<(), String> {
        match a.first() {
            Some(RpcValue::U8(e)) if *e < 8 => Ok(()),
            _ => Err("emote out of range".into()),
        }
    }

    fn registry() -> RpcRegistry {
        let mut r = RpcRegistry::default();
        r.register(
            RpcDef::new(
                1,
                "emote",
                RpcDirection::ClientToServer,
                RpcChannel::Unreliable,
                vec![RpcFieldType::U8],
            )
            .with_validator(emote_validator)
            .with_rate(2),
        )
        .unwrap();
        r.register(RpcDef::new(
            2,
            "announce",
            RpcDirection::Multicast,
            RpcChannel::ReliableOrdered,
            vec![RpcFieldType::Str, RpcFieldType::F32],
        ))
        .unwrap();
        r
    }

    #[test]
    fn args_round_trip_and_reject_malformed_payloads() {
        let vals = vec![RpcValue::Str("hi".into()), RpcValue::F32(1.5), RpcValue::Bool(true)];
        let bytes = encode_args(&vals);
        let schema = [RpcFieldType::Str, RpcFieldType::F32, RpcFieldType::Bool];
        assert_eq!(decode_args(&schema, &bytes).unwrap(), vals);
        assert!(decode_args(&schema, &bytes[..bytes.len() - 1]).is_err());
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(decode_args(&schema, &extra).is_err());
        let nan = encode_args(&[RpcValue::F32(f32::NAN)]);
        assert!(decode_args(&[RpcFieldType::F32], &nan).is_err());
    }

    #[test]
    fn inbound_validation_covers_unknown_direction_schema_and_validator() {
        let r = registry();
        assert!(r.validate_inbound(&ctx(), 1, &[3]).is_ok());
        assert!(r.validate_inbound(&ctx(), 1, &[9]).is_err(), "validator");
        assert!(r.validate_inbound(&ctx(), 1, &[]).is_err(), "schema");
        assert!(r.validate_inbound(&ctx(), 99, &[0]).is_err(), "unknown");
        let p = encode_args(&[RpcValue::Str("x".into()), RpcValue::F32(1.0)]);
        assert!(r.validate_inbound(&ctx(), 2, &p).is_err(), "wrong direction");
        assert!(r.validate_outbound_server(2, &p).is_ok());
        assert!(r.validate_outbound_server(1, &[0]).is_err());
    }

    #[test]
    fn rate_limiter_is_driven_by_ticks() {
        let r = registry();
        let def = r.get(1).unwrap();
        let mut rl = RpcRateLimiter::default();
        // Burst of 2 at tick 0, then dry.
        assert!(rl.allow(1, def, 0));
        assert!(rl.allow(1, def, 0));
        assert!(!rl.allow(1, def, 0));
        // 30 ticks = 0.5 s refills one token at 2/s.
        assert!(rl.allow(1, def, 30));
        assert!(!rl.allow(1, def, 30));
        // Other clients are independent.
        assert!(rl.allow(2, def, 30));
    }
}
