#[must_use]
pub(crate) fn shell_escape(s: &str) -> String {
    // Ordinary Nu strings (without a `$` prefix) never interpolate expressions.
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

/// Only `${NAME}` in manifest defaults is an environment reference, never arbitrary Nu code.
pub(crate) fn env_value(value: &str) -> String {
    let mut parts = Vec::new();
    let mut rest = value;
    while let Some((before, expr)) = rest.split_once("${") {
        let Some((name, after)) = expr.split_once('}') else {
            break;
        };
        if !crate::app_caps::valid_env_name(name) {
            break;
        }
        parts.push(shell_escape(before));
        parts.push(format!("($env.{name}? | default '')"));
        rest = after;
    }
    parts.push(shell_escape(rest));
    format!("({})", parts.join(" + "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn nu_arguments_and_manifest_defaults_are_data_not_code() {
        let value = "a 'quoted' \"path\"\\test; ($env.HOME) | *\nnext";
        let program = format!(
            "^printf '%s:%s' {} {}",
            shell_escape(value),
            env_value("${MODEL_DIR}/scene.xml")
        );
        let output = Command::new("nu")
            .args(["--no-config-file", "--commands", &program])
            .env("MODEL_DIR", "a folder")
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert_eq!(
            output.stdout,
            format!("{value}:a folder/scene.xml").as_bytes()
        );
    }
}
