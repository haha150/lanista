//! `lanista mcp`: lets an AI assistant use Lanista.

use anyhow::Result;

use crate::cli::{Args, Command, Flag, Matches};
use crate::mcp;
use crate::root::Ctx;

pub fn register(root: &mut Command) {
    root.add(
        Command::new("mcp", "Let an AI assistant use Lanista (MCP server)")
            .long(
                "Runs a server for the Model Context Protocol on standard input and output. AI assistants such as\n\
                 Claude Code, Claude Desktop, Codex and Cursor start this command themselves: add it to their\n\
                 settings instead of running it by hand.\n\n\
                 The assistant gets the rights of your API key, which is read from the keyring like for every\n\
                 other command. Give it a Lanista user of its own to limit what it can reach, or --read-only so\n\
                 that it can look but not change anything. Passwords and keys of Lanista users stay hidden from\n\
                 it unless you add --allow-secrets.",
            )
            .example(
                "  # Claude Code\n  claude mcp add lanista -- lanista mcp\n\n  \
                 # Codex\n  codex mcp add lanista -- lanista mcp\n\n  \
                 # Other programs: their list of MCP servers\n  \
                 {\"mcpServers\": {\"lanista\": {\"command\": \"lanista\", \"args\": [\"mcp\"]}}}",
            )
            .args(Args::None)
            .flag(Flag::bool(
                "read-only",
                "only offer tools that change nothing",
            ))
            .flag(Flag::bool(
                "allow-secrets",
                "let the assistant read and reset the API keys, passwords and VPN keys of Lanista users",
            ))
            .run(run),
    );
}

fn run(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    mcp::run(
        ctx,
        mcp::Options {
            read_only: m.bool("read-only"),
            allow_secrets: m.bool("allow-secrets"),
        },
    )
}
