//! Exact version checks shared by runtime validation and generated installers.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

const AFFIX_LIMIT: usize = 256;
const VERSION_LIMIT: usize = 1024;
const NON_ASCII_WHITESPACE: [char; 19] = [
    '\u{0085}', '\u{00a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}',
    '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}', '\u{2028}', '\u{2029}',
    '\u{202f}', '\u{205f}', '\u{3000}',
];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum VersionMatch {
    #[default]
    FullToken,
    Literal {
        prefix: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suffix: Option<String>,
    },
}

pub fn validate_rule(rule: Option<&VersionMatch>) -> Result<()> {
    if let Some(VersionMatch::Literal { prefix, suffix }) = rule {
        for affix in std::iter::once(prefix).chain(suffix.iter()) {
            ensure!(
                !affix.is_empty()
                    && affix.len() <= AFFIX_LIMIT
                    && !affix.chars().any(char::is_control),
                "version match affixes must be nonempty, bounded literals without control characters"
            );
        }
    }
    Ok(())
}

fn expected_version(expected: &str) -> Result<()> {
    ensure!(
        !expected.is_empty()
            && expected.len() <= VERSION_LIMIT
            && !expected.chars().any(char::is_control)
            && !expected.bytes().any(ascii_space),
        "expected version must be a bounded nonempty token"
    );
    Ok(())
}

fn ascii_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c)
}

fn token_space(character: char) -> bool {
    character.is_ascii() && ascii_space(character as u8)
}

enum Matcher<'a> {
    FullToken,
    Literal {
        prefix: &'a str,
        suffix: Option<&'a str>,
    },
}

impl<'a> Matcher<'a> {
    fn new(rule: Option<&'a VersionMatch>) -> Result<Self> {
        validate_rule(rule)?;
        Ok(match rule {
            None | Some(VersionMatch::FullToken) => Self::FullToken,
            Some(VersionMatch::Literal { prefix, suffix }) => Self::Literal {
                prefix,
                suffix: suffix.as_deref(),
            },
        })
    }

    fn accepts(&self, output: &str, expected: &str) -> bool {
        match self {
            Self::FullToken => output
                .split_whitespace()
                .any(|token| token == expected || token.strip_prefix('v') == Some(expected)),
            Self::Literal { prefix, suffix } => {
                let mut candidates = 0;
                let mut matched = false;
                for line in output.split('\n') {
                    let mut rest = line;
                    while let Some(position) = rest.find(prefix) {
                        candidates += 1;
                        rest = &rest[position + prefix.len()..];
                        let value = if let Some(suffix) = suffix {
                            rest.find(suffix).map(|end| &rest[..end])
                        } else {
                            Some(rest.split(token_space).next().unwrap_or(""))
                        };
                        matched |= value == Some(expected);
                    }
                }
                candidates == 1 && matched
            }
        }
    }

    fn awk(&self, expected: &str) -> String {
        let expected = awk_string(expected);
        match self {
            Self::FullToken => {
                // LC_ALL=C makes each literal replacement match its UTF-8 bytes,
                // independent of the runtime's installed locale definitions.
                let normalization = NON_ASCII_WHITESPACE
                    .iter()
                    .map(|value| format!("gsub({},\" \",line);", awk_string(&value.to_string())))
                    .collect::<String>();
                format!(
                    "BEGIN {{ expected={expected} }} {{ line=$0; {normalization} count=split(line,tokens,/[ \\t\\r\\v\\f]+/); for(i=1;i<=count;i++) if(tokens[i]==expected || tokens[i]==\"v\" expected) found=1 }} END {{ exit !found }}"
                )
            }
            Self::Literal { prefix, suffix } => {
                let prefix = awk_string(prefix);
                let extraction = match suffix {
                    Some(suffix) => format!(
                        "ending=index(rest,{}); if(ending) value=substr(rest,1,ending-1); else value=\"\";",
                        awk_string(suffix)
                    ),
                    None => "value=rest; sub(/[ \\t\\r\\v\\f].*$/,\"\",value);".into(),
                };
                format!(
                    "BEGIN {{ expected={expected}; prefix={prefix} }} {{ rest=$0; while(position=index(rest,prefix)) {{ candidates++; rest=substr(rest,position+length(prefix)); {extraction} if(value==expected) found=1 }} }} END {{ exit !(candidates==1 && found) }}"
                )
            }
        }
    }
}

/// The default accepts a complete whitespace-delimited version token, with an
/// optional leading `v`. Literal extraction requires exactly one prefix match;
/// without a suffix, the extracted version ends at the next ASCII whitespace.
pub fn validate(rule: Option<&VersionMatch>, output: &str, expected: &str) -> Result<()> {
    expected_version(expected)?;
    ensure!(
        Matcher::new(rule)?.accepts(output, expected),
        "version output does not contain the exact planned version under its matching rule"
    );
    Ok(())
}

fn awk_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn shell_string(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Emits a POSIX shell check for an already captured output variable. Literal
/// configuration and expected versions are data in a quoted AWK program.
pub fn shell_check(
    rule: Option<&VersionMatch>,
    expected: &str,
    output_variable: &str,
) -> Result<String> {
    expected_version(expected)?;
    ensure!(
        !output_variable.is_empty()
            && output_variable.bytes().enumerate().all(|(index, byte)| {
                byte == b'_' || byte.is_ascii_alphabetic() || index > 0 && byte.is_ascii_digit()
            }),
        "version output variable must be a shell identifier"
    );
    let matcher = Matcher::new(rule)?;
    Ok(format!(
        "printf '%s\\n' \"${output_variable}\" | LC_ALL=C awk {}\n",
        shell_string(&matcher.awk(expected))
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn literal(prefix: &str, suffix: Option<&str>) -> VersionMatch {
        VersionMatch::Literal {
            prefix: prefix.into(),
            suffix: suffix.map(str::to_owned),
        }
    }

    fn shell_accepts(rule: Option<&VersionMatch>, output: &str, expected: &str) -> bool {
        let script = format!(
            "version_output={}\n{}",
            shell_string(output),
            shell_check(rule, expected, "version_output").unwrap()
        );
        Command::new("sh")
            .args(["-c", &script])
            .status()
            .unwrap()
            .success()
    }

    #[test]
    fn full_tokens_preserve_legacy_behavior_without_substring_matches() {
        for (output, expected, accepted) in [
            ("tool 1.2.3", "1.2.3", true),
            ("tool v1.2.3\nlicense", "1.2.3", true),
            ("tool 1.2.30", "1.2.3", false),
            ("tool 1.2.3DEV", "1.2.3", false),
            ("tool 1.2.3-rc.2", "1.2.3", false),
            ("tool 1.2.3-rc.2", "1.2.3-rc.2", true),
            ("tool (1.2.3)", "1.2.3", false),
            ("1.2.2\n1.2.3", "1.2.3", true),
            ("1.2.2\r1.2.3\x0bother\x0cvalue", "1.2.3", true),
        ] {
            assert_eq!(
                validate(None, output, expected).is_ok(),
                accepted,
                "{output}"
            );
            assert_eq!(shell_accepts(None, output, expected), accepted, "{output}");
        }
    }

    #[test]
    fn full_tokens_preserve_unicode_whitespace_and_literal_prefixes_remain_exact() {
        for whitespace in NON_ASCII_WHITESPACE {
            assert!(whitespace.is_whitespace());
            for (token, accepted) in [("1.2.3", true), ("v1.2.3", true), ("1.2.3DEV", false)] {
                let output = format!("tool{whitespace}{token}{whitespace}license");
                assert_eq!(
                    validate(None, &output, "1.2.3").is_ok(),
                    accepted,
                    "U+{:04X}",
                    whitespace as u32
                );
                assert_eq!(
                    shell_accepts(None, &output, "1.2.3"),
                    accepted,
                    "U+{:04X}",
                    whitespace as u32
                );
            }
        }
        let rule = literal("tool\u{00a0}", None);
        for (output, accepted) in [
            ("tool\u{00a0}1.2.3", true),
            ("tool 1.2.3", false),
            ("tool\u{2003}1.2.3", false),
            ("tool\u{202f}1.2.3", false),
        ] {
            assert_eq!(validate(Some(&rule), output, "1.2.3").is_ok(), accepted);
            assert_eq!(shell_accepts(Some(&rule), output, "1.2.3"), accepted);
        }
    }

    #[test]
    fn literal_extraction_preserves_suffixes_and_rejects_ambiguity() {
        for (rule, output, expected, accepted) in [
            (literal("expat_", None), "expat_2.7.3\n", "2.7.3", true),
            (literal("expat_", None), "expat_2.7.3DEV", "2.7.3", false),
            (
                literal("expat_", None),
                "expat_2.7.3-rc.1",
                "2.7.3-rc.1",
                true,
            ),
            (
                literal("version [", Some("]")),
                "version [2.7.3]",
                "2.7.3",
                true,
            ),
            (
                literal("version [", Some("]")),
                "version [2.7.3DEV]",
                "2.7.3",
                false,
            ),
            (
                literal("version [", Some("]")),
                "version [2.7.3",
                "2.7.3",
                false,
            ),
            (
                literal("version [", Some("]")),
                "version [2.7.3\n]",
                "2.7.3",
                false,
            ),
            (
                literal("expat_", None),
                "expat_2.7.3 expat_2.7.3",
                "2.7.3",
                false,
            ),
            (
                literal("expat_", None),
                "expat_2.7.2\nexpat_2.7.3",
                "2.7.3",
                false,
            ),
            (
                literal("expat_", None),
                "expat_2.7.3\nexpat_",
                "2.7.3",
                false,
            ),
            (literal("expat_", None), "version 2.7.3", "2.7.3", false),
        ] {
            assert_eq!(
                validate(Some(&rule), output, expected).is_ok(),
                accepted,
                "{output}"
            );
            assert_eq!(
                shell_accepts(Some(&rule), output, expected),
                accepted,
                "{output}"
            );
        }
    }

    #[test]
    fn shell_renderer_treats_quotes_backslashes_and_shell_text_as_data() {
        let rule = literal("x'\"\\$(false);[", Some("]'\"\\"));
        let expected = "1.2.3'\"\\$(false)";
        let output = format!("x'\"\\$(false);[{expected}]'\"\\");
        assert!(validate(Some(&rule), &output, expected).is_ok());
        assert!(shell_accepts(Some(&rule), &output, expected));
        assert!(shell_accepts(None, expected, expected));
        assert!(shell_check(None, "1.2.3", "output; false").is_err());
    }

    #[test]
    fn rules_reject_empty_excessive_and_control_affixes() {
        for rule in [
            literal("", None),
            literal("prefix", Some("")),
            literal("prefix\n", None),
            literal("prefix", Some("\r")),
            literal(&"p".repeat(AFFIX_LIMIT + 1), None),
        ] {
            assert!(validate_rule(Some(&rule)).is_err());
            assert!(shell_check(Some(&rule), "1.2.3", "output").is_err());
        }
    }
}
