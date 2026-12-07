export interface InlineSegment {
  kind: "text" | "bold" | "code";
  text: string;
}

export interface MarkdownBlock {
  kind: "h2" | "h3" | "li" | "p";
  segments: InlineSegment[];
}

/**
 * Lightweight, zero-dependency, XSS-safe Markdown parser for Changelog / Release Notes.
 * Parses headings (`##`, `###`), bullet lists (`- ` / `* `), bold (`**...**`), and inline code (`` `...` ``)
 * into structured tokens rendered natively in Svelte without `{@html}`.
 */
export function parseSimpleMarkdown(raw: string): MarkdownBlock[] {
  const blocks: MarkdownBlock[] = [];
  for (const rawLine of raw.split(/\r?\n/)) {
    const trimmed = rawLine.trim();
    if (!trimmed || trimmed === "---") continue;

    if (trimmed.startsWith("### ")) {
      blocks.push({
        kind: "h3",
        segments: parseInline(trimmed.slice(4).trim()),
      });
    } else if (trimmed.startsWith("## ")) {
      blocks.push({
        kind: "h2",
        segments: parseInline(trimmed.slice(3).trim()),
      });
    } else if (trimmed.startsWith("- ") || trimmed.startsWith("* ")) {
      blocks.push({
        kind: "li",
        segments: parseInline(trimmed.slice(2).trim()),
      });
    } else {
      blocks.push({
        kind: "p",
        segments: parseInline(trimmed),
      });
    }
  }
  return blocks;
}

function parseInline(text: string): InlineSegment[] {
  const segments: InlineSegment[] = [];
  const regex = /(\*\*[^*]+\*\*|`[^`]+`)/g;
  let lastIdx = 0;
  let match: RegExpExecArray | null;

  while ((match = regex.exec(text)) !== null) {
    if (match.index > lastIdx) {
      segments.push({ kind: "text", text: text.slice(lastIdx, match.index) });
    }
    const token = match[0];
    if (token.startsWith("**") && token.endsWith("**")) {
      segments.push({ kind: "bold", text: token.slice(2, -2) });
    } else if (token.startsWith("`") && token.endsWith("`")) {
      segments.push({ kind: "code", text: token.slice(1, -1) });
    } else {
      segments.push({ kind: "text", text: token });
    }
    lastIdx = match.index + token.length;
  }

  if (lastIdx < text.length) {
    segments.push({ kind: "text", text: text.slice(lastIdx) });
  }

  return segments;
}
