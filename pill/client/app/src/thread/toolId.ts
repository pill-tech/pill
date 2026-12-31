// A tool's own name, off the id a harness gives it. Alone here: what reads an id needs none of the words said of tools
// (`actionLanguage.ts`).

/**
 * A tool id with the Pill server's own prefixes taken off (`mcp__pill__item_file`, `mcp:pill:item_file`,
 * `pill:item_file`, an older line's `pill: item_file`, and Antigravity's `mcp_pill_thread_create`, `pill.board_read`,
 * `pill_thread_create`). A tool whose own name starts so (`pill_cua_click`, `pill_router_connect`,
 * `mcp_pill_cua_click`) keeps it.
 */
export function bareToolId(toolId: string | null | undefined): string {
  return String(toolId ?? "")
    .trim()
    .replace(/^mcp__pill__/, "")
    .replace(/^mcp:pill:/, "")
    .replace(/^pill:\s*/, "")
    .replace(/^(?:mcp_pill_|pill\.|pill_)(?!(?:cua|router)(?:_|$))(?=[a-z])/, "");
}
