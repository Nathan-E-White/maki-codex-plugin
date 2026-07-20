use serde::{Deserialize, Serialize};

pub const DASHBOARD_URI: &str = "ui://maki/run-console";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Operation {
    pub name: &'static str,
    pub risk: &'static str,
    pub status: &'static str,
    pub read_only: bool,
    pub requires_sealed_token: bool,
}

pub const OPERATIONS: &[Operation] = &[
    Operation {
        name: "maki_doctor",
        risk: "read",
        status: "Checking Maki readiness",
        read_only: true,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_plan_enrollment",
        risk: "read",
        status: "Planning project enrollment",
        read_only: true,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_execute_enrollment",
        risk: "write",
        status: "Enrolling project",
        read_only: false,
        requires_sealed_token: true,
    },
    Operation {
        name: "maki_plan_delegation",
        risk: "read",
        status: "Sealing delegation plan",
        read_only: true,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_start_run",
        risk: "write",
        status: "Starting isolated Maki run",
        read_only: false,
        requires_sealed_token: true,
    },
    Operation {
        name: "maki_list_runs",
        risk: "read",
        status: "Listing Maki runs",
        read_only: true,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_get_run",
        risk: "read",
        status: "Reading Maki run",
        read_only: true,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_wait_run",
        risk: "read",
        status: "Leasing and waiting for Maki",
        read_only: true,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_answer_run",
        risk: "write",
        status: "Answering bounded run question",
        read_only: false,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_plan_resume",
        risk: "read",
        status: "Planning Maki resume",
        read_only: true,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_resume_run",
        risk: "write",
        status: "Resuming Maki run",
        read_only: false,
        requires_sealed_token: true,
    },
    Operation {
        name: "maki_cancel_run",
        risk: "reduce",
        status: "Cancelling Maki run",
        read_only: false,
        requires_sealed_token: false,
    },
    Operation {
        name: "maki_get_handoff",
        risk: "read",
        status: "Reading verified handoff",
        read_only: true,
        requires_sealed_token: false,
    },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MenuItem {
    pub name: String,
    pub label: String,
    pub risk: String,
    pub output_template: String,
}

pub fn menu_projection() -> Vec<MenuItem> {
    OPERATIONS
        .iter()
        .map(|op| MenuItem {
            name: op.name.into(),
            label: op.status.into(),
            risk: op.risk.into(),
            output_template: DASHBOARD_URI.into(),
        })
        .collect()
}
