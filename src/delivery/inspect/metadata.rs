use super::*;

pub(super) fn colon_fields(bytes: &[u8]) -> Result<BTreeMap<String, Vec<String>>> {
    let text = std::str::from_utf8(bytes)?;
    let mut result: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut last = None;
    for line in text.lines() {
        ensure!(
            !line.contains('\r') && !line.contains('\0'),
            "invalid control character"
        );
        if let Some(cont) = line.strip_prefix(' ') {
            let key: &String = last
                .as_ref()
                .context("control continuation without field")?;
            let target = &mut result.get_mut(key).unwrap()[0];
            target.push('\n');
            target.push_str(if cont == "." { "" } else { cont });
        } else {
            ensure!(!line.is_empty(), "unexpected control paragraph");
            let (key, value) = line
                .split_once(':')
                .context("malformed package control field")?;
            ensure!(
                !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                "invalid control key"
            );
            ensure!(
                result
                    .insert(key.into(), vec![value.trim_start_matches(' ').to_owned()])
                    .is_none(),
                "duplicate package control field"
            );
            last = Some(key.to_owned());
        }
    }
    Ok(result)
}
pub(super) fn equals_fields(bytes: &[u8]) -> Result<BTreeMap<String, Vec<String>>> {
    let mut result = BTreeMap::<String, Vec<String>>::new();
    for line in std::str::from_utf8(bytes)?.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        ensure!(
            !line.chars().any(|c| c.is_control()),
            "invalid metadata control character"
        );
        let (key, value) = line
            .split_once(" = ")
            .context("invalid native metadata field")?;
        result.entry(key.into()).or_default().push(value.into());
    }
    Ok(result)
}
pub(super) fn allowed_fields(
    fields: &BTreeMap<String, Vec<String>>,
    allowed: &[&str],
    repeated: &[&str],
) -> Result<()> {
    for (key, values) in fields {
        ensure!(
            allowed.contains(&key.as_str()),
            "unexpected native metadata field: {key}"
        );
        ensure!(
            repeated.contains(&key.as_str()) || values.len() == 1,
            "repeated singleton native metadata field: {key}"
        );
    }
    Ok(())
}
pub(super) fn value(
    fields: &BTreeMap<String, Vec<String>>,
    key: &str,
    expected: &str,
) -> Result<()> {
    ensure!(
        fields.get(key).is_some_and(|v| v == &[expected]),
        "native metadata {key} differs from plan"
    );
    Ok(())
}
pub(super) fn optional_value(
    fields: &BTreeMap<String, Vec<String>>,
    key: &str,
    expected: Option<&str>,
) -> Result<()> {
    if let Some(v) = expected.filter(|v| !v.is_empty()) {
        value(fields, key, v)
    } else {
        ensure!(
            !fields.contains_key(key),
            "unexpected native metadata {key}"
        );
        Ok(())
    }
}
pub(super) fn numeric(fields: &BTreeMap<String, Vec<String>>, key: &str) -> Result<u64> {
    fields
        .get(key)
        .and_then(|v| v.first())
        .context("missing numeric metadata")?
        .parse::<u64>()
        .context("invalid numeric metadata")
}
