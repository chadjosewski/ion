//! llama-server's options that let a model or a client run programs, change
//! files, reach other servers or open this computer to others.

/// One such option of llama-server b12110: its names and the variable it is
/// also read from.
pub(crate) struct RiskyOption {
    pub(super) names: &'static [&'static str],
    pub(super) variable: Option<&'static str>,
    /// While it is on, llama-server allows only web pages of this computer
    /// (`origins::TOOLS`).
    pub(super) keeps_pages_local: bool,
}

const fn tools(names: &'static [&'static str], variable: &'static str) -> RiskyOption {
    RiskyOption {
        names,
        variable: Some(variable),
        keeps_pages_local: true,
    }
}

/// The options, in the order ion names them.
pub(crate) const OPTIONS: &[RiskyOption] = &[
    tools(&["--tools"], "LLAMA_ARG_TOOLS"),
    tools(&["-ag", "--agent"], "LLAMA_ARG_AGENT"),
    tools(&["--mcp-servers-config"], "LLAMA_ARG_MCP_SERVERS_CONFIG"),
    tools(&["--mcp-servers-json"], "LLAMA_ARG_MCP_SERVERS_JSON"),
    tools(
        &["--ui-mcp-proxy", "--webui-mcp-proxy"],
        "LLAMA_ARG_UI_MCP_PROXY",
    ),
];

/// The names and variables of the options that keep pages local, counted.
const LOCAL: (usize, usize) = {
    let (mut names, mut variables, mut at) = (0, 0, 0);
    while at < OPTIONS.len() {
        if OPTIONS[at].keeps_pages_local {
            names += OPTIONS[at].names.len();
            variables += OPTIONS[at].variable.is_some() as usize;
        }
        at += 1;
    }
    (names, variables)
};

/// The names of the options that keep pages local.
pub(super) const LOCAL_NAMES: [&str; LOCAL.0] = {
    let mut all = [""; LOCAL.0];
    let (mut at, mut filled) = (0, 0);
    while at < OPTIONS.len() {
        let mut name = 0;
        while OPTIONS[at].keeps_pages_local && name < OPTIONS[at].names.len() {
            all[filled] = OPTIONS[at].names[name];
            filled += 1;
            name += 1;
        }
        at += 1;
    }
    all
};

/// Their variables.
pub(super) const LOCAL_VARIABLES: [&str; LOCAL.1] = {
    let mut all = [""; LOCAL.1];
    let (mut at, mut filled) = (0, 0);
    while at < OPTIONS.len() {
        if let (true, Some(variable)) = (OPTIONS[at].keeps_pages_local, OPTIONS[at].variable) {
            all[filled] = variable;
            filled += 1;
        }
        at += 1;
    }
    all
};
