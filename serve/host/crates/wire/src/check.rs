//! A contract as data (`rpc::SCHEMA`, `kernel::SCHEMA` and `blocks::SCHEMA`, made by serve/contract/gen.mjs) and the check of a JSON value against one of
//! its types. The same check as the TypeScript `check` the generator writes:
//!
//! - [`Mode::Producer`] (what the host must send): every field is there (null where it may be, absent only where the
//!   contract says it may be left out), every enum value is a known one (never `unknown`), and nothing the contract
//!   doesn't name is sent.
//! - [`Mode::Consumer`] (what an app must read): optional fields may be absent or null; enum values and fields this
//!   version doesn't know are fine.
//!
//! A union is a shared set of fields and the one body its tag names (the blocks contract's `Block`). A producer's
//! has a known tag, its fields and no others. A consumer reads one it can't (a tag this version doesn't know, a
//! body that doesn't read) as its `unknown` field, so that field being a string is all it asks. A field named
//! `blocks.X` is a type, union or enum of another contract, found by its prefix in `imports`.

use serde_json::Value;

/// A contract: its enums, its types, its unions and its methods (none for one that isn't RPC), and the contracts its
/// fields may name as `prefix.Type`.
#[derive(Debug)]
pub struct Schema {
    pub enums: &'static [EnumSchema],
    pub types: &'static [TypeSchema],
    pub unions: &'static [UnionSchema],
    pub methods: &'static [MethodSchema],
    pub imports: &'static [(&'static str, &'static Schema)],
}

/// An enum's values, and what a value a consumer doesn't know is read as (one of them, or `unknown`, its own state).
#[derive(Debug)]
pub struct EnumSchema {
    pub name: &'static str,
    pub values: &'static [&'static str],
    pub unknown: &'static str,
}

/// A type's fields, each with its spec (`T`, `T?`, `[T]`, `{T}`), and the optional ones a producer may leave out.
#[derive(Debug)]
pub struct TypeSchema {
    pub name: &'static str,
    pub fields: &'static [(&'static str, &'static str)],
    pub may_omit: &'static [&'static str],
}

/// A union: `shared` fields every one has, and `variants` (tag value, type), the body the `tag` field names. `host_only`
/// fields are shared fields only the host writes. `unknown` is the shared string field a consumer draws for one it can't read.
#[derive(Debug)]
pub struct UnionSchema {
    pub name: &'static str,
    pub tag: &'static str,
    pub shared: &'static [(&'static str, &'static str)],
    pub host_only: &'static [&'static str],
    pub variants: &'static [(&'static str, &'static str)],
    pub unknown: &'static str,
}

/// A method: who may call it, the type of what it takes and of what it answers with.
#[derive(Debug)]
pub struct MethodSchema {
    pub name: &'static str,
    pub who: &'static [&'static str],
    pub params: &'static str,
    pub result: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Producer,
    Consumer,
}

struct Spec<'a> {
    opt: bool,
    list: bool,
    map: bool,
    of: &'a str,
}

fn parse(spec: &str) -> Spec<'_> {
    let (opt, s) = spec.strip_suffix('?').map_or((false, spec), |s| (true, s));
    let list = s.starts_with('[') && s.ends_with(']');
    let map = s.starts_with('{') && s.ends_with('}');
    Spec { opt, list, map, of: if list || map { &s[1..s.len() - 1] } else { s } }
}

impl Schema {
    pub fn method(&self, name: &str) -> Option<&MethodSchema> {
        self.methods.iter().find(|m| m.name == name)
    }

    pub fn enum_schema(&self, name: &str) -> Option<&EnumSchema> {
        self.enums.iter().find(|e| e.name == name)
    }

    pub fn type_schema(&self, name: &str) -> Option<&TypeSchema> {
        self.types.iter().find(|t| t.name == name)
    }

    pub fn union_schema(&self, name: &str) -> Option<&UnionSchema> {
        self.unions.iter().find(|u| u.name == name)
    }

    /// The contract a dotted name (`blocks.Block`) is in, and the name there.
    fn import<'a>(&self, of: &'a str) -> Option<(&'static Schema, &'a str)> {
        let (prefix, name) = of.split_once('.')?;
        self.imports.iter().find(|(p, _)| *p == prefix).map(|(_, s)| (*s, name))
    }

    /// The problems with `value` as the contract type `ty`; none is an empty list.
    pub fn check(&self, ty: &str, value: &Value, mode: Mode) -> Vec<String> {
        let mut out = Vec::new();
        self.check_type(ty, value, mode, ty, &mut out);
        out
    }

    /// The problems with `value` as a whole spec (`T`, `[T]`, `{T}`), such as what a kernel command prints.
    pub fn check_spec(&self, spec: &str, value: &Value, mode: Mode) -> Vec<String> {
        let mut out = Vec::new();
        self.check_value(spec, value, mode, parse(spec).of, &mut out);
        out
    }

    fn check_type(&self, ty: &str, value: &Value, mode: Mode, at: &str, out: &mut Vec<String>) {
        if let Some((schema, name)) = self.import(ty) {
            schema.check_type(name, value, mode, at, out);
            return;
        }
        if let Some(u) = self.union_schema(ty) {
            self.check_union(u, value, mode, at, out);
            return;
        }
        let Some(t) = self.type_schema(ty) else {
            out.push(format!("{at}: no type {ty} in the contract"));
            return;
        };
        let Value::Object(obj) = value else {
            out.push(format!("{at}: not an object"));
            return;
        };
        self.check_fields(t.fields, t.may_omit, obj, mode, at, out);
        if mode == Mode::Producer {
            for k in obj.keys() {
                if !t.fields.iter().any(|(f, _)| f == k) {
                    out.push(format!("{at}.{k}: not in the contract"));
                }
            }
        }
    }

    fn check_fields(
        &self,
        fields: &[(&str, &str)],
        may_omit: &[&str],
        obj: &serde_json::Map<String, Value>,
        mode: Mode,
        at: &str,
        out: &mut Vec<String>,
    ) {
        for &(name, spec) in fields {
            match obj.get(name) {
                None | Some(Value::Null) => {
                    if !parse(spec).opt {
                        out.push(format!("{at}.{name}: missing"));
                    } else if mode == Mode::Producer && obj.get(name).is_none() && !may_omit.contains(&name) {
                        out.push(format!("{at}.{name}: missing (send null)"));
                    }
                }
                Some(v) => self.check_value(spec, v, mode, &format!("{at}.{name}"), out),
            }
        }
    }

    /// A producer's union has a known tag, its shared fields (each optional one may be left out), that variant's fields
    /// and no others. A consumer reads what it can't as the `unknown` field, so it asks only that this is a string
    /// (what `decodeBlock` does: a type this version doesn't know, or a body that doesn't read, is not an error).
    fn check_union(&self, u: &UnionSchema, value: &Value, mode: Mode, at: &str, out: &mut Vec<String>) {
        let Value::Object(obj) = value else {
            out.push(format!("{at}: not an object"));
            return;
        };
        if mode == Mode::Consumer {
            if obj.get(u.unknown).is_some_and(|v| !v.is_string()) {
                out.push(format!("{at}.{}: not a string", u.unknown));
            }
            return;
        }
        let may_omit: Vec<&str> = u.shared.iter().filter(|(_, spec)| parse(spec).opt).map(|(f, _)| *f).collect();
        self.check_fields(u.shared, &may_omit, obj, mode, at, out);
        let variant = obj.get(u.tag).and_then(Value::as_str).and_then(|tag| u.variants.iter().find(|(t, _)| *t == tag));
        let Some(&(_, ty)) = variant else {
            out.push(format!("{at}.{}: {} is not a {}", u.tag, obj.get(u.tag).unwrap_or(&Value::Null), u.name));
            return;
        };
        let Some(t) = self.type_schema(ty) else {
            out.push(format!("{at}: no type {ty} in the contract"));
            return;
        };
        self.check_fields(t.fields, t.may_omit, obj, mode, at, out);
        for k in obj.keys() {
            if k != u.tag && !u.shared.iter().chain(t.fields).any(|(f, _)| f == k) {
                out.push(format!("{at}.{k}: not in the contract"));
            }
        }
    }

    fn check_value(&self, spec: &str, v: &Value, mode: Mode, at: &str, out: &mut Vec<String>) {
        let s = parse(spec);
        if s.list {
            match v {
                Value::Array(xs) => {
                    for (i, x) in xs.iter().enumerate() {
                        self.check_value(s.of, x, mode, &format!("{at}[{i}]"), out);
                    }
                }
                _ => out.push(format!("{at}: not a list")),
            }
            return;
        }
        if s.map {
            match v {
                Value::Object(xs) => {
                    for (k, x) in xs {
                        self.check_value(s.of, x, mode, &format!("{at}.{k}"), out);
                    }
                }
                _ => out.push(format!("{at}: not a map")),
            }
            return;
        }
        let ok = match s.of {
            "json" => return,
            "string" => v.is_string(),
            "int" => v.is_i64() || v.is_u64(),
            "bool" => v.is_boolean(),
            of => {
                if let Some((schema, name)) = self.import(of) {
                    if let Some(e) = schema.enum_schema(name) {
                        match v.as_str() {
                            None => out.push(format!("{at}: not a string")),
                            Some(w) if mode == Mode::Producer && !e.values.contains(&w) => {
                                out.push(format!("{at}: {v} is not a {name}"));
                            }
                            Some(_) => {}
                        }
                    } else {
                        schema.check_type(name, v, mode, at, out);
                    }
                    return;
                }
                if let Some(e) = self.enum_schema(of) {
                    match v.as_str() {
                        None => false,
                        Some(w) => {
                            if mode == Mode::Producer && !e.values.contains(&w) {
                                out.push(format!("{at}: {v} is not a {of}"));
                            }
                            true
                        }
                    }
                } else {
                    self.check_type(of, v, mode, at, out);
                    return;
                }
            }
        };
        if !ok {
            let what = match s.of {
                "int" => "an integer",
                "bool" => "a bool",
                _ => "a string",
            };
            out.push(format!("{at}: not {what}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, Schema};
    use crate::rpc::SCHEMA;
    use serde_json::json;

    fn problems(ty: &str, v: &serde_json::Value, mode: Mode) -> Vec<String> {
        let s: &Schema = &SCHEMA;
        s.check(ty, v, mode)
    }

    #[test]
    fn a_producer_sends_every_field_and_only_known_words() {
        let ok = json!({"agent": "a", "name": null, "role": "member"});
        assert_eq!(problems("GrantedAgent", &ok, Mode::Producer), Vec::<String>::new());
        let left_out = json!({"agent": "a", "role": "member"});
        assert_eq!(problems("GrantedAgent", &left_out, Mode::Producer), ["GrantedAgent.name: missing (send null)"]);
        assert_eq!(problems("GrantedAgent", &left_out, Mode::Consumer), Vec::<String>::new());
        let extra = json!({"agent": "a", "name": null, "role": "member", "new": 1});
        assert_eq!(problems("GrantedAgent", &extra, Mode::Producer), ["GrantedAgent.new: not in the contract"]);
        assert_eq!(problems("GrantedAgent", &extra, Mode::Consumer), Vec::<String>::new());
        let word = json!({"agent": "a", "name": null, "role": "unknown"});
        assert_eq!(
            problems("GrantedAgent", &word, Mode::Producer),
            [r#"GrantedAgent.role: "unknown" is not a AgentRole"#]
        );
        assert_eq!(problems("GrantedAgent", &word, Mode::Consumer), Vec::<String>::new());
    }

    #[test]
    fn lists_maps_and_json() {
        let bad = json!({"projects": [{"id": 1}], "error": null});
        assert_eq!(problems("Projects", &bad, Mode::Consumer), ["Projects.projects[0].id: not a string"]);
        let missing = json!({"agent": "a"});
        assert_eq!(problems("GrantedAgent", &missing, Mode::Consumer), ["GrantedAgent.role: missing"]);
        let entry = json!({"id": "e", "seq": 1, "botId": "b", "threadId": null, "rev": 0, "kind": "agent", "turn": 1,
            "data": {"anything": [1, "two"]}, "createdAt": 1, "updatedAt": 1});
        assert_eq!(problems("Entry", &entry, Mode::Producer), Vec::<String>::new());
    }

    #[test]
    fn a_spec_checks_each_item_of_a_list() {
        let s: &Schema = &crate::kernel::SCHEMA;
        let agents = json!([{"name": "a", "description": "", "home": "/h", "model": null, "effort": null, "harness": "claude", "builtin": false},
            {"name": "b", "description": "", "home": "/h", "model": null, "effort": null, "harness": "frobnicator", "builtin": false}]);
        assert_eq!(
            s.check_spec("[Agent]", &agents, Mode::Producer),
            [r#"Agent[1].harness: "frobnicator" is not a Harness"#]
        );
        assert_eq!(s.check_spec("[Agent]", &agents, Mode::Consumer), Vec::<String>::new());
        assert_eq!(s.check_spec("[Agent]", &json!({}), Mode::Consumer), ["Agent: not a list"]);
    }

    #[test]
    fn a_producer_sends_a_union_with_a_known_tag_and_no_other_keys() {
        let s: &Schema = &crate::blocks::SCHEMA;
        let ok = json!({"type": "text", "id": "b1", "fallback": "Hello", "md": "Hello", "agent": "bot-1"});
        assert_eq!(s.check("Block", &ok, Mode::Producer), Vec::<String>::new());
        let rows = json!({"type": "rows", "id": "b2", "fallback": "One", "items": [{"title": "One", "tone": "good"}]});
        assert_eq!(s.check("Block", &rows, Mode::Producer), Vec::<String>::new());
        let unknown = json!({"type": "hologram", "id": "b3", "fallback": "x"});
        assert_eq!(s.check("Block", &unknown, Mode::Producer), [r#"Block.type: "hologram" is not a Block"#]);
        let extra = json!({"type": "text", "id": "b1", "fallback": "Hello", "md": "Hello", "colour": "red"});
        assert_eq!(s.check("Block", &extra, Mode::Producer), ["Block.colour: not in the contract"]);
        let broken = json!({"type": "text", "id": "b1", "fallback": "Hello"});
        assert_eq!(s.check("Block", &broken, Mode::Producer), ["Block.md: missing"]);
        let word =
            json!({"type": "rows", "id": "b2", "fallback": "One", "items": [{"title": "One", "tone": "unknown"}]});
        assert_eq!(s.check("Block", &word, Mode::Producer), [r#"Block.items[0].tone: "unknown" is not a Tone"#]);
    }

    #[test]
    fn a_consumer_reads_a_block_it_cannot_as_its_fallback() {
        let s: &Schema = &crate::blocks::SCHEMA;
        let newer = json!({"type": "hologram", "id": "b3", "fallback": "x", "depth": 3});
        assert_eq!(s.check("Block", &newer, Mode::Consumer), Vec::<String>::new());
        let broken = json!({"type": "text", "id": "b1", "fallback": "x", "md": 7});
        assert_eq!(s.check("Block", &broken, Mode::Consumer), Vec::<String>::new());
        let no_twin = json!({"type": "hologram", "id": "b3", "fallback": 4});
        assert_eq!(s.check("Block", &no_twin, Mode::Consumer), ["Block.fallback: not a string"]);
    }

    #[test]
    fn a_host_type_names_blocks_by_their_contract() {
        let section = |place: &str, block: serde_json::Value| json!({"id": "s1", "title": "Release", "place": place, "source": "blocks", "blocks": [block], "state": "filled"});
        let text = json!({"type": "text", "id": "b1", "fallback": "Hello", "md": "Hello"});
        assert_eq!(problems("PageSection", &section("page", text.clone()), Mode::Producer), Vec::<String>::new());
        assert_eq!(
            problems("PageSection", &section("elsewhere", text), Mode::Producer),
            [r#"PageSection.place: "elsewhere" is not a Place"#]
        );
        let newer = section("shelf", json!({"type": "hologram", "id": "b3", "fallback": "x"}));
        assert_eq!(problems("PageSection", &newer, Mode::Consumer), Vec::<String>::new());
        let bad = section("page", json!({"type": "hologram", "id": "b3", "fallback": "x"}));
        assert_eq!(
            problems("PageSection", &bad, Mode::Producer),
            [r#"PageSection.blocks[0].type: "hologram" is not a Block"#]
        );
    }

    #[test]
    fn every_method_names_types_the_contract_has() {
        for m in SCHEMA.methods {
            assert!(SCHEMA.type_schema(m.params).is_some(), "{}", m.name);
            assert!(SCHEMA.type_schema(m.result).is_some(), "{}", m.name);
        }
    }
}
