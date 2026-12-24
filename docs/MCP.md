# Approved archive sharing over MCP

Anamnesis shares individual copies chosen in the Mac app. Use **Archive →
Approved sharing → Review new copy** to enter an approved passage. From an
SSD Archive answer, open a citation and choose **Review passage for sharing**
to start with that excerpt. Edit both fields to remove confidential details
before selecting the approval checkbox and publishing the copy. You can
revoke access to a copy from the same panel. Revocation applies to subsequent
requests. A provider may retain text already returned to it.

## What the connector can access

The Node server uses only these locations beneath the **Approved** directory
shown in the app.

| Location | Access | Data |
| --- | --- | --- |
| `Published/catalogue.json` | Read | The exact approved titles and passages with opaque IDs |
| `Inbox/` | Write | Suggestions waiting for the owner's review |

The server uses no Anamnesis settings, credentials, private indexes, originals,
imported chat files, or private memory files. It takes no paths from assistant
tool calls. For process-level isolation, run it with access only to the
`Published` directory mounted read-only and the `Inbox` directory mounted
read-write. Mount the published **directory** so that atomic approvals and
revocations remain visible. Keep the rest of the SSD outside the connector's
mounts.

The tools are `search_approved_archive`, `read_approved_passage`, and
`suggest_memory`. Search uses words in approved copies. The suggestion tool
returns `pending_review` and can refer to IDs of approved copies. In Anamnesis,
choose **Refresh sharing → Review suggestion**, then edit and save the
private memory or dismiss it. Saving a suggestion does not share it. The
connector can hold up to 200 approved copies and 200 inbox entries.

## Start with a local connection

Use Node.js 22.12 or later and run `npm ci` at the repository root. In the
desktop preview, choose **Prepare MCP sharing** and note the **Approved**
folder path. Use paths for your installation in the examples below.

### Claude Desktop

Add the following entry to Claude Desktop's local MCP configuration and
restart Claude Desktop. Use your absolute Node executable path
(`command -v node` prints it).

```json
{
  "mcpServers": {
    "anamnesis-approved-archive": {
      "command": "/opt/homebrew/bin/node",
      "args": [
        "/absolute/path/HERMES-LLM/apps/mcp/server.mjs",
        "--approved-dir",
        "/Volumes/Anamnesis/Anamnesis/Approved",
        "--client",
        "Claude"
      ]
    }
  }
}
```

Local transport uses standard input and output and opens no network listener.
[Claude Desktop setup](https://support.claude.com/en/articles/10949351-getting-started-with-local-mcp-servers-on-claude-desktop)
· [MCP local server configuration](https://modelcontextprotocol.io/docs/develop/connect-local-servers)

### ChatGPT Desktop

Where the desktop app offers local plugins, register a private local
marketplace and use a portable plugin with the two files below. Keep these
machine-specific files private. Run the plugin in a local desktop thread.

`plugin.json`

```json
{
  "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
  "name": "anamnesis-approved-archive",
  "version": "0.1.0",
  "description": "Search approved Anamnesis archive copies and suggest memories"
}
```

`mcp.json`

```json
{
  "$schema": "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json",
  "mcpServers": {
    "anamnesis-approved-archive": {
      "type": "stdio",
      "command": "/opt/homebrew/bin/node",
      "args": [
        "/absolute/path/HERMES-LLM/apps/mcp/server.mjs",
        "--approved-dir",
        "/Volumes/Anamnesis/Anamnesis/Approved",
        "--client",
        "ChatGPT"
      ]
    }
  }
}
```

[ChatGPT local marketplace setup](https://developers.openai.com/plugins/build/plugins#install-a-local-plugin-manually)
· [Desktop MCP configuration](https://developers.openai.com/plugins/deploy/desktop-only)

## Connect through the web

Remote connectors use authenticated Streamable HTTP. The Anamnesis process
listens on loopback. Route it through an HTTPS reverse proxy or supported
private tunnel for the assistants you use. Configure your OAuth provider's
authorization code flow with PKCE. It must support the client's registration
method and issue a JWT access token with the external MCP URL as its audience,
your account as its subject and these scopes as needed.

- `archive:read` enables search and reading.
- `memory:suggest` enables the suggestion inbox.

Start the resource server with your approved directory and OAuth settings.

```sh
HERMES_MCP_RESOURCE=https://hermes.example.com/mcp \
HERMES_MCP_ISSUER=https://identity.example.com \
HERMES_MCP_JWKS=https://identity.example.com/.well-known/jwks.json \
HERMES_MCP_SUBJECT=your-oauth-account-subject \
HERMES_MCP_PORT=17739 \
node apps/mcp/server.mjs --http --approved-dir '/Volumes/Anamnesis/Anamnesis/Approved'
```

Proxy `/mcp` and `/.well-known/oauth-protected-resource/mcp` to the loopback
listener. Preserve the Authorization header. The server checks the
configured issuer, signature, audience, subject and expiration, and accepts
RS256 or ES256 signed access tokens. It advertises scopes in protected-resource
metadata and exposes only the tools granted to each connection. The OAuth
provider handles sign-in, token issuance, and client registration.

- In **ChatGPT web**, eligible Business and Enterprise/Edu workspace admins
  can add a custom MCP server. Set the registered HTTPS URL or supported
  tunnel and select OAuth. Use an account with the needed workspace
  permissions. [ChatGPT custom MCP](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt)
  · [OpenAI OAuth requirements](https://developers.openai.com/plugins/build/auth)
- In **Claude**, add a custom web connector using the same HTTPS resource
  and its OAuth settings. The endpoint must be reachable from Anthropic's
  infrastructure or through a supported tunnel. [Claude remote MCP](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)

The connection is tied to the **Approved** directory supplied at launch.
When switching archives, configure the connector for the intended directory.
Use a fictional approved passage to check search, reading, revocation and
the review inbox before allowing real material. The local MCP and HTTP
protocol tests use invented data and test credentials.
