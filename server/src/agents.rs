use crate::desk;
use axum::{
    extract::Query,
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize)]
pub struct AgentReadiness {
    pub id: String,
    pub label: String,
    pub command: String,
    pub installed: bool,
    pub ready: bool,
    pub status: String,
    pub auth_hint: String,
    pub install_hint: String,
    pub login_command: String,
}

struct AgentProbeSpec {
    id: &'static str,
    label: &'static str,
    command: &'static str,
    env_keys: &'static [&'static str],
    config_dirs: &'static [&'static str],
    auth_hint: &'static str,
    install_hint: &'static str,
    login_command: &'static str,
}

const PROBE_SPECS: &[AgentProbeSpec] = &[
    AgentProbeSpec {
        id: "agy",
        label: "AGY (Antigravity)",
        command: "agy",
        env_keys: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        config_dirs: &[".gemini", ".gemini/antigravity-cli"],
        auth_hint: "Run `agy login` or set GEMINI_API_KEY",
        install_hint: "Install Antigravity CLI (`agy`)",
        login_command: "agy login",
    },
    AgentProbeSpec {
        id: "nio",
        label: "NioAI",
        command: "nio",
        env_keys: &[
            "NIO_API_KEY",
            "OPENROUTER_API_KEY",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
        ],
        config_dirs: &[".nio"],
        auth_hint: "Run `nio auth` or set an API key in NioCM Vault",
        install_hint: "Install NioAI CLI (`npm i -g @nio-labs/nio`)",
        login_command: "nio auth",
    },
    AgentProbeSpec {
        id: "claude",
        label: "Claude Code",
        command: "claude",
        env_keys: &["ANTHROPIC_API_KEY"],
        config_dirs: &[".claude", ".config/claude"],
        auth_hint: "Run `claude login` or set ANTHROPIC_API_KEY",
        install_hint: "Install Claude Code (`npm i -g @anthropic-ai/claude-code`)",
        login_command: "claude login",
    },
    AgentProbeSpec {
        id: "codex",
        label: "Codex CLI",
        command: "codex",
        env_keys: &["OPENAI_API_KEY"],
        config_dirs: &[".codex", ".config/codex"],
        auth_hint: "Run `codex login` or set OPENAI_API_KEY",
        install_hint: "Install Codex CLI (`npm i -g @openai/codex`)",
        login_command: "codex login",
    },
    AgentProbeSpec {
        id: "gemini",
        label: "Gemini CLI",
        command: "gemini",
        env_keys: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        config_dirs: &[".gemini", ".config/gemini"],
        auth_hint: "Run `gemini` to sign in or set GEMINI_API_KEY",
        install_hint: "Install Gemini CLI (`npm i -g @google/gemini-cli`)",
        login_command: "gemini",
    },
    AgentProbeSpec {
        id: "opencode",
        label: "OpenCode",
        command: "opencode",
        env_keys: &["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "OPENROUTER_API_KEY"],
        config_dirs: &[".config/opencode", ".local/share/opencode"],
        auth_hint: "Run `opencode auth login` or set provider API key",
        install_hint: "Install OpenCode (`curl -fsSL https://opencode.ai/install | bash`)",
        login_command: "opencode auth login",
    },
    AgentProbeSpec {
        id: "aider",
        label: "Aider",
        command: "aider",
        env_keys: &["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY"],
        config_dirs: &[".aider"],
        auth_hint: "Set OPENAI_API_KEY or ANTHROPIC_API_KEY in Vault",
        install_hint: "Install Aider (`pip install aider-chat`)",
        login_command: "aider --version",
    },
];

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn find_binary_in_path(bin: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return true;
        }
        if cfg!(windows) {
            for ext in ["exe", "cmd", "bat"] {
                if dir.join(format!("{bin}.{ext}")).is_file() {
                    return true;
                }
            }
        }
    }
    false
}

pub fn classify_readiness(installed: bool, has_auth: bool) -> (&'static str, bool) {
    if !installed {
        ("not_installed", false)
    } else if has_auth {
        ("ready", true)
    } else {
        ("needs_auth", false)
    }
}

fn has_any_env(keys: &[&str]) -> bool {
    keys.iter().any(|k| {
        std::env::var(k)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
    })
}

fn has_nonempty_config_dir(home: Option<&Path>, dirs: &[&str]) -> bool {
    let Some(h) = home else {
        return false;
    };
    dirs.iter().any(|rel| {
        let dir = h.join(rel);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return false;
        };
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.is_file() {
                path.metadata().map(|m| m.len() > 0).unwrap_or(false)
            } else {
                path.is_dir()
                    && std::fs::read_dir(&path)
                        .map(|mut sub| sub.next().is_some())
                        .unwrap_or(false)
            }
        })
    })
}

pub fn probe_all_agents() -> Vec<AgentReadiness> {
    let home = home_dir();
    PROBE_SPECS
        .iter()
        .map(|spec| {
            let installed = find_binary_in_path(spec.command);
            let has_auth = has_any_env(spec.env_keys)
                || has_nonempty_config_dir(home.as_deref(), spec.config_dirs);
            let (status, ready) = classify_readiness(installed, has_auth);
            AgentReadiness {
                id: spec.id.to_string(),
                label: spec.label.to_string(),
                command: spec.command.to_string(),
                installed,
                ready,
                status: status.to_string(),
                auth_hint: spec.auth_hint.to_string(),
                install_hint: spec.install_hint.to_string(),
                login_command: spec.login_command.to_string(),
            }
        })
        .collect()
}

pub async fn agents_status_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let agents = tokio::task::spawn_blocking(probe_all_agents)
        .await
        .unwrap_or_default();
    Json(json!({ "ok": true, "agents": agents })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_readiness_covers_all_states() {
        assert_eq!(classify_readiness(false, false), ("not_installed", false));
        assert_eq!(classify_readiness(false, true), ("not_installed", false));
        assert_eq!(classify_readiness(true, false), ("needs_auth", false));
        assert_eq!(classify_readiness(true, true), ("ready", true));
    }

    #[test]
    fn probe_all_agents_returns_expected_catalog() {
        let list = probe_all_agents();
        assert!(list.iter().any(|a| a.id == "nio"));
        assert!(list.iter().any(|a| a.id == "claude"));
        assert!(list.iter().any(|a| a.id == "codex"));
    }

    #[test]
    fn empty_config_dir_does_not_count_as_auth() {
        let tmp = std::env::temp_dir().join(format!("niocm_agent_probe_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join(".claude")).unwrap();
        assert!(!has_nonempty_config_dir(Some(&tmp), &[".claude"]));

        std::fs::write(tmp.join(".claude").join("credentials.json"), "{}").unwrap();
        assert!(has_nonempty_config_dir(Some(&tmp), &[".claude"]));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
