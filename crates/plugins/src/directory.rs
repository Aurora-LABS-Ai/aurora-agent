//! The Add directory (today's `lib/plugins/directory.ts`): public servers with
//! their setup written. `{{KEY}}` is for the user to fill in.

use crate::form::Typed;
use crate::model::{ServerConfig, Transport};

#[derive(Debug)]
pub(crate) struct Entry {
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
    pub group: &'static str,
    pub transport: Transport,
    /// Command and arguments, or the address for a remote server.
    pub run: &'static [&'static str],
    pub env: &'static [(&'static str, &'static str)],
    pub headers: &'static [(&'static str, &'static str)],
    /// The placeholder and what to ask for.
    pub needs: &'static [(&'static str, &'static str)],
    /// Found in an installed server's command, arguments or address.
    pub mark: &'static str,
    pub docs: &'static str,
}

const fn local(
    id: &'static str,
    name: &'static str,
    blurb: &'static str,
    group: &'static str,
    run: &'static [&'static str],
    mark: &'static str,
    docs: &'static str,
) -> Entry {
    Entry {
        id,
        name,
        blurb,
        group,
        transport: Transport::Stdio,
        run,
        env: &[],
        headers: &[],
        needs: &[],
        mark,
        docs,
    }
}

pub(crate) const GROUPS: [&str; 4] = ["Popular", "Developer tools", "Data & docs", "Work"];
const POPULAR: &str = GROUPS[0];
const DEVELOPER: &str = GROUPS[1];
const DATA: &str = GROUPS[2];
const WORK: &str = GROUPS[3];

pub(crate) const DIRECTORY: [Entry; 19] = [
    Entry {
        env: &[(
            "GITHUB_PERSONAL_ACCESS_TOKEN",
            "{{GITHUB_PERSONAL_ACCESS_TOKEN}}",
        )],
        needs: &[(
            "GITHUB_PERSONAL_ACCESS_TOKEN",
            "a GitHub personal access token",
        )],
        ..local(
            "github",
            "GitHub",
            "Issues, pull requests, files and search",
            POPULAR,
            &["npx", "-y", "@modelcontextprotocol/server-github"],
            "@modelcontextprotocol/server-github",
            "https://www.npmjs.com/package/@modelcontextprotocol/server-github",
        )
    },
    local(
        "playwright",
        "Playwright",
        "Drive a real browser: navigate, click, read",
        POPULAR,
        &["npx", "-y", "@playwright/mcp@latest"],
        "@playwright/mcp",
        "https://github.com/microsoft/playwright-mcp",
    ),
    Entry {
        needs: &[("FOLDER", "the folder the server may touch")],
        ..local(
            "filesystem",
            "Filesystem",
            "Read and write inside folders you choose",
            POPULAR,
            &["npx", "-y", "@modelcontextprotocol/server-filesystem", "{{FOLDER}}"],
            "@modelcontextprotocol/server-filesystem",
            "https://www.npmjs.com/package/@modelcontextprotocol/server-filesystem",
        )
    },
    local(
        "context7",
        "Context7",
        "Current documentation for any library",
        POPULAR,
        &["npx", "-y", "@upstash/context7-mcp"],
        "@upstash/context7-mcp",
        "https://github.com/upstash/context7",
    ),
    Entry {
        needs: &[("CONNECTION_STRING", "the postgres:// connection string")],
        ..local(
            "postgres",
            "Postgres",
            "Query and inspect a PostgreSQL database",
            POPULAR,
            &["npx", "-y", "@modelcontextprotocol/server-postgres", "{{CONNECTION_STRING}}"],
            "@modelcontextprotocol/server-postgres",
            "https://www.npmjs.com/package/@modelcontextprotocol/server-postgres",
        )
    },
    Entry {
        needs: &[("SUPABASE_ACCESS_TOKEN", "a Supabase personal access token")],
        ..local(
            "supabase",
            "Supabase",
            "Manage and query your Supabase projects",
            POPULAR,
            &[
                "npx",
                "-y",
                "@supabase/mcp-server-supabase@latest",
                "--access-token",
                "{{SUPABASE_ACCESS_TOKEN}}",
            ],
            "@supabase/mcp-server-supabase",
            "https://github.com/supabase-community/supabase-mcp",
        )
    },
    local(
        "git",
        "Git",
        "Log, diff, blame and status of local repos (needs uv)",
        DEVELOPER,
        &["uvx", "mcp-server-git"],
        "mcp-server-git",
        "https://pypi.org/project/mcp-server-git/",
    ),
    local(
        "sentry",
        "Sentry",
        "Errors and releases; signs in through your browser",
        DEVELOPER,
        &["npx", "-y", "mcp-remote", "https://mcp.sentry.dev/mcp"],
        "mcp.sentry.dev",
        "https://docs.sentry.io/product/sentry-mcp/",
    ),
    local(
        "linear",
        "Linear",
        "Issues and projects; signs in through your browser",
        DEVELOPER,
        &["npx", "-y", "mcp-remote", "https://mcp.linear.app/sse"],
        "mcp.linear.app",
        "https://linear.app/docs/mcp",
    ),
    local(
        "figma",
        "Figma",
        "Read designs and components; signs in through your browser",
        DEVELOPER,
        &["npx", "-y", "mcp-remote", "https://mcp.figma.com/mcp"],
        "mcp.figma.com",
        "https://help.figma.com/hc/en-us/articles/32132100833559",
    ),
    local(
        "memory",
        "Memory graph",
        "A knowledge graph the agent can add to and recall",
        DEVELOPER,
        &["npx", "-y", "@modelcontextprotocol/server-memory"],
        "@modelcontextprotocol/server-memory",
        "https://www.npmjs.com/package/@modelcontextprotocol/server-memory",
    ),
    local(
        "sequential-thinking",
        "Sequential thinking",
        "Step-by-step reasoning scratchpad as a tool",
        DEVELOPER,
        &["npx", "-y", "@modelcontextprotocol/server-sequential-thinking"],
        "@modelcontextprotocol/server-sequential-thinking",
        "https://www.npmjs.com/package/@modelcontextprotocol/server-sequential-thinking",
    ),
    Entry {
        transport: Transport::Http,
        ..local(
            "cloudflare-docs",
            "Cloudflare docs",
            "Search Cloudflare's documentation",
            DEVELOPER,
            &["https://docs.mcp.cloudflare.com/mcp"],
            "docs.mcp.cloudflare.com",
            "https://developers.cloudflare.com/agents/model-context-protocol/mcp-servers-for-cloudflare/",
        )
    },
    Entry {
        env: &[(
            "OPENAPI_MCP_HEADERS",
            r#"{"Authorization":"Bearer {{NOTION_TOKEN}}","Notion-Version":"2022-06-28"}"#,
        )],
        needs: &[("NOTION_TOKEN", "a Notion internal integration token")],
        ..local(
            "notion",
            "Notion",
            "Pages and databases in your workspace",
            DATA,
            &["npx", "-y", "@notionhq/notion-mcp-server"],
            "@notionhq/notion-mcp-server",
            "https://github.com/makenotion/notion-mcp-server",
        )
    },
    Entry {
        env: &[("BRAVE_API_KEY", "{{BRAVE_API_KEY}}")],
        needs: &[("BRAVE_API_KEY", "a Brave Search API key")],
        ..local(
            "brave-search",
            "Brave Search",
            "Web search for the agent",
            DATA,
            &["npx", "-y", "@modelcontextprotocol/server-brave-search"],
            "@modelcontextprotocol/server-brave-search",
            "https://www.npmjs.com/package/@modelcontextprotocol/server-brave-search",
        )
    },
    local(
        "fetch",
        "Fetch",
        "Read a web page as text (needs uv)",
        DATA,
        &["uvx", "mcp-server-fetch"],
        "mcp-server-fetch",
        "https://pypi.org/project/mcp-server-fetch/",
    ),
    Entry {
        transport: Transport::Http,
        headers: &[("Authorization", "Bearer {{HF_TOKEN}}")],
        needs: &[("HF_TOKEN", "a Hugging Face token (optional)")],
        ..local(
            "huggingface",
            "Hugging Face",
            "Models, datasets and Spaces",
            DATA,
            &["https://huggingface.co/mcp"],
            "huggingface.co",
            "https://huggingface.co/settings/mcp",
        )
    },
    Entry {
        env: &[
            ("SLACK_BOT_TOKEN", "{{SLACK_BOT_TOKEN}}"),
            ("SLACK_TEAM_ID", "{{SLACK_TEAM_ID}}"),
        ],
        needs: &[
            ("SLACK_BOT_TOKEN", "a Slack bot token (xoxb-…)"),
            ("SLACK_TEAM_ID", "the Slack team id (T…)"),
        ],
        ..local(
            "slack",
            "Slack",
            "Read channels and post messages",
            WORK,
            &["npx", "-y", "@modelcontextprotocol/server-slack"],
            "@modelcontextprotocol/server-slack",
            "https://www.npmjs.com/package/@modelcontextprotocol/server-slack",
        )
    },
    Entry {
        needs: &[("STRIPE_SECRET_KEY", "a Stripe secret key")],
        ..local(
            "stripe",
            "Stripe",
            "Customers, payments and products",
            WORK,
            &[
                "npx",
                "-y",
                "@stripe/mcp",
                "--tools=all",
                "--api-key={{STRIPE_SECRET_KEY}}",
            ],
            "@stripe/mcp",
            "https://docs.stripe.com/mcp",
        )
    },
];

impl Entry {
    /// The add form for this entry, placeholders left to be filled.
    pub fn typed(&self) -> Typed {
        let lines = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut typed = Typed {
            name: self.id.into(),
            transport: self.transport,
            env: lines(self.env),
            headers: lines(self.headers),
            ..Typed::default()
        };
        if self.transport == Transport::Stdio {
            // A bare `npx` does not start from a Rust process on Windows.
            let command = self.run[0];
            typed.command = if command == "npx" && cfg!(windows) {
                "npx.cmd".into()
            } else {
                command.into()
            };
            typed.args = self.run[1..].join(" ");
        } else {
            typed.url = self.run[0].into();
        }
        typed
    }

    /// What has to be filled in, and where to read more.
    pub fn note(&self) -> String {
        if self.needs.is_empty() {
            return format!("Nothing to fill in. Docs: {}", self.docs);
        }
        let parts: Vec<String> = self
            .needs
            .iter()
            .map(|(key, what)| format!("{{{{{key}}}}} with {what}"))
            .collect();
        format!("Replace {}. Docs: {}", parts.join(", and "), self.docs)
    }

    pub fn installed<'a>(&self, servers: impl IntoIterator<Item = &'a ServerConfig>) -> bool {
        servers.into_iter().any(|server| {
            server.command.iter().any(|c| c.contains(self.mark))
                || server.args.iter().any(|a| a.contains(self.mark))
                || server.url.iter().any(|u| u.contains(self.mark))
        })
    }
}
