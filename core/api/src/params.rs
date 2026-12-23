//! Checking a params object against a row, before anything runs.

use serde_json::Value;

use crate::Method;
use crate::schema::{Ty, parse};

/// Whether `params` is what `method` takes: an object, every required param there, none unknown, each of its type.
/// A named type (an object the caller made up) is not looked into: params are scalars and lists of them today.
pub fn validate(method: &Method, params: &Value) -> Result<(), String> {
    let Some(obj) = params.as_object() else {
        return Err(format!("{}: params must be an object", method.name));
    };
    for key in obj.keys() {
        if !method.params.iter().any(|p| p.name == key) {
            return Err(format!("{}: unknown param {key}", method.name));
        }
    }
    for p in method.params {
        match obj.get(p.name) {
            None if p.required => return Err(format!("{}: missing param {}", method.name, p.name)),
            Some(v) if !v.is_null() && !fits(p.ty, v) => {
                return Err(format!(
                    "{}: param {} is not a {}",
                    method.name, p.name, p.ty
                ));
            }
            Some(Value::Null) if p.required => {
                return Err(format!("{}: missing param {}", method.name, p.name));
            }
            _ => {}
        }
    }
    Ok(())
}

fn fits(expr: &str, v: &Value) -> bool {
    fn go(t: &Ty<'_>, v: &Value) -> bool {
        match t {
            Ty::String => v.is_string(),
            Ty::Bool => v.is_boolean(),
            Ty::Int => v.is_i64() || v.is_u64(),
            Ty::Json | Ty::Named(_) => true,
            Ty::List(t) => v.as_array().is_some_and(|a| a.iter().all(|x| go(t, x))),
            Ty::Map(t) => v.as_object().is_some_and(|o| o.values().all(|x| go(t, x))),
            Ty::Nullable(t) => v.is_null() || go(t, v),
        }
    }
    parse(expr).is_some_and(|t| go(&t, v))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::method;

    #[test]
    fn checks_names_types_and_required() {
        let m = method("backup.add").unwrap();
        assert!(validate(m, &json!({"entry": "codex", "at": 1})).is_ok());
        assert!(
            validate(m, &json!({"at": 1}))
                .unwrap_err()
                .contains("missing param entry")
        );
        assert!(
            validate(m, &json!({"entry": "codex", "at": "1"}))
                .unwrap_err()
                .contains("not a int")
        );
        assert!(
            validate(m, &json!({"entry": "codex", "nope": 1}))
                .unwrap_err()
                .contains("unknown param")
        );
        assert!(validate(m, &json!([])).is_err());
    }

    /// `replaces` belongs to `hostclaim.turn` (a rebind that names the session it replaces), not to any other row: the check
    /// refuses unknown params, so a host sending it to the wrong row would never reach the core.
    #[test]
    fn replaces_is_a_param_of_hostclaim_turn_alone() {
        let turn = method("hostclaim.turn").unwrap();
        let base = |extra: Value| {
            let mut p = json!({"conversation": "c", "turn": 1, "person": "", "revokeSeen": 0, "cwd": "/w",
                "sessionId": "s", "rebind": true});
            p.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            p
        };
        assert!(validate(turn, &base(json!({"replaces": "old"}))).is_ok());
        assert!(
            validate(turn, &base(json!({"replaces": 7})))
                .unwrap_err()
                .contains("not a string")
        );
        let claim = method("hostclaim.claim").unwrap();
        assert!(
            validate(
                claim,
                &json!({"conversation": "c", "kind": "terminal", "replaces": "old"})
            )
            .unwrap_err()
            .contains("unknown param replaces")
        );
    }
}
