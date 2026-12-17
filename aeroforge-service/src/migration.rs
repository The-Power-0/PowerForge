// Import only cooling preferences. Never replay hardware readbacks or unrelated commands.
use serde_json::{json, Value};
use std::{fs, io::{self, Read, Write}, path::Path};

fn validated(source: &Value) -> Option<Value> {
    let mode = source.get("activeFanProfile")?.as_str()?;
    if !matches!(mode, "auto" | "max" | "custom") { return None; }
    let mut result = json!({"activeFanProfile": mode});
    if mode == "custom" {
        for side in ["cpu", "gpu"] {
            let points = source["activeFanCurves"][side].as_array()?;
            if !(2..=66).contains(&points.len()) { return None; }
            let (mut last_t, mut last_s) = (0, 0);
            let mut clean = Vec::new();
            for point in points {
                let t = point["tempC"].as_u64()?;
                let s = point["speedPercent"].as_u64()?;
                if !(30..=95).contains(&t) || t <= last_t || s < last_s || s > 100 { return None; }
                clean.push(json!({"tempC":t,"speedPercent":s}));
                (last_t, last_s) = (t, s);
            }
            if last_s != 100 { return None; }
            result["activeFanCurves"][side] = Value::Array(clean);
        }
    }
    Some(result)
}

pub fn import(source: &Path, dest: &Path, mut defaults: Value) -> io::Result<Value> {
    let mut bytes = Vec::new();
    fs::File::open(source)?.take(1_048_577).read_to_end(&mut bytes)?;
    if bytes.len() > 1_048_576 { return Err(io::ErrorKind::InvalidData.into()); }
    let source: Value = serde_json::from_slice(bytes.strip_prefix(&[239,187,191]).unwrap_or(&bytes))?;
    let clean = validated(&source).ok_or(io::ErrorKind::InvalidData)?;
    let backup = dest.join("pre-migration-control.json.bak");
    match fs::File::create_new(&backup) {
        Ok(mut f) => { f.write_all(&bytes)?; f.sync_all()?; }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    if fs::read(backup)? != bytes { return Err(io::ErrorKind::InvalidData.into()); }
    defaults["activeFanProfile"] = clean["activeFanProfile"].clone();
    defaults["activeFanCurves"] = clean["activeFanCurves"].clone();
    Ok(defaults)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_limits_scope_and_preserves_original() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("source");
        let original = br#"{"activeFanProfile":"max","activePowerProfile":"turbo","gpuTuning":true}"#;
        fs::write(&p, original).unwrap();
        let out = import(&p, d.path(), json!({"activePowerProfile":"balanced"})).unwrap();
        assert_eq!(out["activeFanProfile"], "max");
        assert_eq!(out["activePowerProfile"], "balanced");
        assert!(out.get("gpuTuning").is_none());
        fs::write(&p, br#"{"activeFanProfile":"auto"}"#).unwrap();
        assert!(import(&p, d.path(), json!({})).is_err());
        assert_eq!(fs::read(d.path().join("pre-migration-control.json.bak")).unwrap(), original);
    }
    #[test]
    fn invalid_curve_rejected() {
        let mut v = json!({"activeFanProfile":"custom"});
        assert!(validated(&v).is_none());
        for side in ["cpu","gpu"] {
            v["activeFanCurves"][side] = json!([{"tempC":40,"speedPercent":35},{"tempC":85,"speedPercent":100}]);
        }
        assert!(validated(&v).is_some());
        v["activeFanCurves"]["gpu"][1]["speedPercent"] = json!(101);
        assert!(validated(&v).is_none());
    }
}
