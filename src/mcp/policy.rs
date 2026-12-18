use crate::config::AiPolicy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolTier {
    ReadOnly,
    SafeAction,
    FullAdmin,
}

pub fn tool_tier(name: &str) -> ToolTier {
    match name {
        "get_status"
        | "get_telemetry"
        | "list_processes"
        | "list_services"
        | "list_docker"
        | "get_docker_logs"
        | "list_wsl"
        | "get_storage"
        | "file_list"
        | "file_read"
        | "get_network"
        | "list_firewall"
        | "get_event_logs"
        | "get_audit_logs" => ToolTier::ReadOnly,

        "switch_mode"
        | "trim_user_apps"
        | "service_control"
        | "docker_control"
        | "wsl_control"
        | "screen_off"
        | "lock_workstation" => ToolTier::SafeAction,

        _ => ToolTier::FullAdmin,
    }
}

pub fn is_tool_allowed(policy: AiPolicy, name: &str) -> bool {
    match (policy, tool_tier(name)) {
        (AiPolicy::ReadOnly, ToolTier::ReadOnly) => true,
        (AiPolicy::ReadOnly, _) => false,
        (AiPolicy::SafeActions, ToolTier::ReadOnly | ToolTier::SafeAction) => true,
        (AiPolicy::SafeActions, ToolTier::FullAdmin) => false,
        (AiPolicy::FullAdmin, _) => true,
    }
}
