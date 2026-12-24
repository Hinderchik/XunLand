//! D-Bus powered integrations: MPRIS, freedesktop notifications, UPower and BlueZ.

pub mod bluetooth;
pub mod mpris;
pub mod notifications;
pub mod upower;

/// Decode common variant shapes that different toolkits use for the same value.
pub(crate) fn value_as_string(v: &zbus::zvariant::OwnedValue) -> Option<String> {
    use zbus::zvariant::Value;
    match &**v {
        Value::Str(s) => Some(s.to_string()),
        Value::ObjectPath(p) => Some(p.to_string()),
        Value::U32(n) => Some(n.to_string()),
        Value::I32(n) => Some(n.to_string()),
        Value::U64(n) => Some(n.to_string()),
        Value::I64(n) => Some(n.to_string()),
        Value::Signature(s) => Some(s.to_string()),
        _ => None,
    }
}

pub(crate) fn value_as_i64(v: &zbus::zvariant::OwnedValue) -> Option<i64> {
    use zbus::zvariant::Value;
    match &**v {
        Value::I64(n) => Some(*n),
        Value::U64(n) => i64::try_from(*n).ok(),
        Value::I32(n) => Some(*n as i64),
        Value::U32(n) => Some(*n as i64),
        Value::I16(n) => Some(*n as i64),
        Value::U16(n) => Some(*n as i64),
        Value::U8(n) => Some(*n as i64),
        Value::F64(n) => Some(*n as i64),
        _ => None,
    }
}

pub(crate) fn value_as_f64(v: &zbus::zvariant::OwnedValue) -> Option<f64> {
    use zbus::zvariant::Value;
    match &**v {
        Value::F64(n) => Some(*n),
        Value::I64(n) => Some(*n as f64),
        Value::U64(n) => Some(*n as f64),
        Value::I32(n) => Some(*n as f64),
        Value::U32(n) => Some(*n as f64),
        Value::U8(n) => Some(*n as f64),
        _ => None,
    }
}

pub(crate) fn value_as_bool(v: &zbus::zvariant::OwnedValue) -> Option<bool> {
    use zbus::zvariant::Value;
    match &**v {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

pub(crate) fn value_as_u32(v: &zbus::zvariant::OwnedValue) -> Option<u32> {
    use zbus::zvariant::Value;
    match &**v {
        Value::U32(n) => Some(*n),
        Value::I32(n) => u32::try_from(*n).ok(),
        Value::U64(n) => u32::try_from(*n).ok(),
        Value::I64(n) => u32::try_from(*n).ok(),
        Value::U16(n) => Some(*n as u32),
        Value::U8(n) => Some(*n as u32),
        _ => None,
    }
}

pub(crate) fn value_as_string_vec(v: &zbus::zvariant::OwnedValue) -> Option<Vec<String>> {
    use zbus::zvariant::Value;
    match &**v {
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr.iter() {
                match item {
                    Value::Str(s) => out.push(s.to_string()),
                    Value::ObjectPath(p) => out.push(p.to_string()),
                    _ => return None,
                }
            }
            Some(out)
        }
        _ => None,
    }
}
