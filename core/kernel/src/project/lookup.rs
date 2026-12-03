//! A project by the name a person types: its id, or an alias `project-id --list` shows for it (a git remote or a path).
//! Read-only, and it never writes projects.json.

use std::path::Path;

use serde_json::Value;

use super::{comparable, normalize};

/// The id of the project `name` stands for in `<state>/projects.json`. `Ok(None)` when none does (and when there is no
/// registry yet); an error says why the registry can't be read or that the name stands for more than one project.
pub fn lookup(state: &Path, name: &str) -> Result<Option<String>, String> {
    let file = state.join("projects.json");
    let reg: Value = match std::fs::read_to_string(&file) {
        Ok(t) => {
            serde_json::from_str(&t).map_err(|_| format!("{} is not a registry", file.display()))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", file.display())),
    };
    let Some(projects) = reg.get("projects").and_then(Value::as_object) else {
        return Ok(None);
    };
    if projects.contains_key(name) {
        return Ok(Some(name.to_owned()));
    }
    // Remotes are stored in their normal form, paths as they were written.
    let wants = [comparable(name), comparable(&normalize(name))];
    let mut hits: Vec<&String> = projects
        .iter()
        .filter(|(_, p)| {
            ["remotes", "paths"].iter().any(|k| {
                p.get(k)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .any(|a| wants.contains(&comparable(a)))
            })
        })
        .map(|(id, _)| id)
        .collect();
    hits.sort();
    match hits[..] {
        [] => Ok(None),
        [one] => Ok(Some(one.clone())),
        _ => Err(format!("{name} stands for more than one project")),
    }
}
