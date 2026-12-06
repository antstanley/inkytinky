/**
 * Lightweight, zero-dependency OKF v0.2 YAML frontmatter splitter and metadata extractor.
 *
 * Handles quoted/unquoted scalars, inline/block tag lists, nested key-value summaries
 * (`trust`, `lifecycle`), and structured `sources:` footnote declarations.
 */

import { invariant } from '#lib/assert.ts';

/** Single OKF v0.2 source entry declared under YAML frontmatter `sources:`. */
interface FrontmatterSource {
  readonly id: string;
  readonly resource?: string;
  readonly title?: string;
}

/** Parsed OKF v0.2 frontmatter metadata for the document reader's ProvenanceCard. */
export interface DocumentFrontmatter {
  readonly type?: string;
  readonly title?: string;
  readonly description?: string;
  readonly resource?: string;
  readonly review_scope?: string;
  readonly source_sha256?: string;
  readonly trust?: string;
  readonly lifecycle?: string;
  readonly tags: readonly string[];
  readonly sources: readonly FrontmatterSource[];
}

/** Result of splitting raw Markdown into OKF frontmatter metadata and body text. */
export interface SplitMarkdownDocument {
  readonly hasFrontmatter: boolean;
  readonly metadata: DocumentFrontmatter;
  readonly body: string;
}

const EMPTY_METADATA: DocumentFrontmatter = {
  tags: [],
  sources: [],
};

interface MutableFrontmatter {
  type?: string;
  title?: string;
  description?: string;
  resource?: string;
  review_scope?: string;
  source_sha256?: string;
  trust?: string;
  lifecycle?: string;
  tags: string[];
  sources: { id: string; resource?: string; title?: string }[];
}

/** Splits optional leading YAML frontmatter (`--- ... ---`) from Markdown body text. */
export function splitFrontmatter(rawMarkdown: string): SplitMarkdownDocument {
  invariant(typeof rawMarkdown === 'string', 'rawMarkdown must be a string');
  const cleaned = rawMarkdown.startsWith('\uFEFF') ? rawMarkdown.slice(1) : rawMarkdown;
  const normalized = cleaned.replaceAll('\r\n', '\n');

  if (!normalized.startsWith('---\n')) {
    return { hasFrontmatter: false, metadata: EMPTY_METADATA, body: normalized };
  }

  const lines = normalized.split('\n');
  let closingIndex = -1;
  for (let i = 1; i < lines.length; i += 1) {
    if (lines[i]?.trim() === '---') {
      closingIndex = i;
      break;
    }
  }

  if (closingIndex === -1) {
    return { hasFrontmatter: false, metadata: EMPTY_METADATA, body: normalized };
  }

  const headerLines = lines.slice(1, closingIndex);
  const body = lines
    .slice(closingIndex + 1)
    .join('\n')
    .replace(/^\n+/, '');
  const metadata = parseHeaderLines(headerLines);
  invariant(Array.isArray(metadata.tags), 'parsed frontmatter tags must be an array');
  return { hasFrontmatter: true, metadata, body };
}

function unquoteYamlScalar(raw: string): string {
  const trimmed = raw.trim();
  if (
    trimmed.length >= 2 &&
    ((trimmed.startsWith('"') && trimmed.endsWith('"')) ||
      (trimmed.startsWith("'") && trimmed.endsWith("'")))
  ) {
    return trimmed.slice(1, -1).replaceAll('\\"', '"').replaceAll("\\'", "'");
  }
  return trimmed;
}

function parseInlineArray(raw: string): string[] {
  const inner = raw.trim().slice(1, -1).trim();
  if (inner.length === 0) {
    return [];
  }
  return inner
    .split(',')
    .map((item) => unquoteYamlScalar(item))
    .filter((item) => item.length > 0);
}

type ActiveBlock = 'none' | 'tags' | 'sources' | 'trust' | 'lifecycle';

function parseHeaderLines(lines: readonly string[]): DocumentFrontmatter {
  const out: MutableFrontmatter = { tags: [], sources: [] };
  let block: ActiveBlock = 'none';

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();
    if (trimmed.length === 0 || trimmed.startsWith('#')) {
      continue;
    }

    const isIndented = rawLine.startsWith(' ') || rawLine.startsWith('\t');
    if (isIndented) {
      applyIndentedLine(trimmed, block, out);
      continue;
    }

    block = applyTopLevelLine(trimmed, out);
  }

  return out;
}

function applyTopLevelLine(trimmed: string, out: MutableFrontmatter): ActiveBlock {
  const colonIdx = trimmed.indexOf(':');
  if (colonIdx <= 0) {
    return 'none';
  }
  const key = trimmed.slice(0, colonIdx).trim();
  const value = trimmed.slice(colonIdx + 1).trim();

  if (key === 'tags') {
    if (value.startsWith('[') && value.endsWith(']')) {
      out.tags.push(...parseInlineArray(value));
      return 'none';
    }
    return 'tags';
  }
  if (key === 'sources') {
    return 'sources';
  }
  if (key === 'trust' || key === 'lifecycle') {
    if (value.length > 0) {
      out[key] = unquoteYamlScalar(value);
      return 'none';
    }
    return key;
  }

  assignScalarField(key, unquoteYamlScalar(value), out);
  return 'none';
}

function assignScalarField(key: string, value: string, out: MutableFrontmatter): void {
  if (value.length === 0) {
    return;
  }
  switch (key) {
    case 'type':
      out.type = value;
      break;
    case 'title':
      out.title = value;
      break;
    case 'description':
      out.description = value;
      break;
    case 'resource':
      out.resource = value;
      break;
    case 'review_scope':
      out.review_scope = value;
      break;
    case 'source_sha256':
      out.source_sha256 = value;
      break;
    default:
      break;
  }
}

function applyIndentedLine(trimmed: string, block: ActiveBlock, out: MutableFrontmatter): void {
  if (block === 'tags' && trimmed.startsWith('-')) {
    const tag = unquoteYamlScalar(trimmed.slice(1));
    if (tag.length > 0) {
      out.tags.push(tag);
    }
    return;
  }

  if (block === 'sources') {
    applySourceLine(trimmed, out);
    return;
  }

  if (block === 'trust' || block === 'lifecycle') {
    const colonIdx = trimmed.indexOf(':');
    if (colonIdx > 0) {
      const subKey = trimmed.slice(0, colonIdx).trim();
      const subVal = unquoteYamlScalar(trimmed.slice(colonIdx + 1));
      if (
        subVal.length > 0 &&
        (subKey === 'tier' || subKey === 'status' || out[block] === undefined)
      ) {
        out[block] = subVal;
      }
    }
  }
}

function applySourceLine(trimmed: string, out: MutableFrontmatter): void {
  if (trimmed.startsWith('-')) {
    const rest = trimmed.slice(1).trim();
    const colonIdx = rest.indexOf(':');
    if (colonIdx > 0 && rest.slice(0, colonIdx).trim() === 'id') {
      const id = unquoteYamlScalar(rest.slice(colonIdx + 1));
      if (id.length > 0) {
        out.sources.push({ id });
      }
    }
    return;
  }

  const current = out.sources[out.sources.length - 1];
  if (current === undefined) {
    return;
  }
  const colonIdx = trimmed.indexOf(':');
  if (colonIdx <= 0) {
    return;
  }
  const field = trimmed.slice(0, colonIdx).trim();
  const val = unquoteYamlScalar(trimmed.slice(colonIdx + 1));
  if (val.length === 0) {
    return;
  }
  if (field === 'resource') {
    current.resource = val;
  } else if (field === 'title') {
    current.title = val;
  }
}
