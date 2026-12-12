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

/** Structured automated assessment telemetry embedded under YAML frontmatter `assessment:`. */
export interface FrontmatterAssessment {
  readonly completed_at?: string;
  readonly overall_ms?: number;
  readonly inference_ms?: number;
  readonly decode_tok_s?: number;
  readonly avg_ttft_ms?: number;
  readonly turns?: number;
  readonly context_prefix_tokens?: number;
  readonly peak_prompt_tokens?: number;
  readonly total_completion_tokens?: number;
  readonly peak_vram_mib?: number;
  readonly estimated_cost_usd?: number;
  readonly platform?: string;
  readonly provider?: string;
  readonly model?: string;
  readonly cartridge_mode?: string;
  readonly cartridges: readonly string[];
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
  readonly assessment?: FrontmatterAssessment;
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

interface MutableAssessment {
  completed_at?: string;
  overall_ms?: number;
  inference_ms?: number;
  decode_tok_s?: number;
  avg_ttft_ms?: number;
  turns?: number;
  context_prefix_tokens?: number;
  peak_prompt_tokens?: number;
  total_completion_tokens?: number;
  peak_vram_mib?: number;
  estimated_cost_usd?: number;
  platform?: string;
  provider?: string;
  model?: string;
  cartridge_mode?: string;
  cartridges: string[];
}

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
  assessment?: MutableAssessment;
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
  if (trimmed.length >= 2 && trimmed.startsWith('"') && trimmed.endsWith('"')) {
    try {
      const parsed: unknown = JSON.parse(trimmed);
      if (typeof parsed === 'string') {
        return parsed;
      }
    } catch {
      // Fall through to permissive unescape for non-JSON YAML double-quoted strings.
    }
    return trimmed.slice(1, -1).replaceAll('\\"', '"').replaceAll('\\\\', '\\');
  }
  if (trimmed.length >= 2 && trimmed.startsWith("'") && trimmed.endsWith("'")) {
    return trimmed.slice(1, -1).replaceAll("''", "'").replaceAll("\\'", "'");
  }
  return trimmed;
}

function stripUnquotedComment(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed.startsWith('"') || trimmed.startsWith("'")) {
    return trimmed;
  }
  const commentMatch = /\s+#/.exec(trimmed);
  if (commentMatch !== null) {
    return trimmed.slice(0, commentMatch.index).trim();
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

type ActiveBlock =
  | 'none'
  | 'tags'
  | 'sources'
  | 'trust'
  | 'lifecycle'
  | 'assessment'
  | 'assessment_cartridges';

function hasAssessmentData(assessment: MutableAssessment): boolean {
  return (
    assessment.completed_at !== undefined ||
    assessment.overall_ms !== undefined ||
    assessment.inference_ms !== undefined ||
    assessment.decode_tok_s !== undefined ||
    assessment.avg_ttft_ms !== undefined ||
    assessment.turns !== undefined ||
    assessment.context_prefix_tokens !== undefined ||
    assessment.peak_prompt_tokens !== undefined ||
    assessment.total_completion_tokens !== undefined ||
    assessment.peak_vram_mib !== undefined ||
    assessment.estimated_cost_usd !== undefined ||
    assessment.platform !== undefined ||
    assessment.provider !== undefined ||
    assessment.model !== undefined ||
    assessment.cartridge_mode !== undefined ||
    assessment.cartridges.length > 0
  );
}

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
      block = applyIndentedLine(trimmed, block, out);
      continue;
    }

    block = applyTopLevelLine(trimmed, out);
  }

  if (out.assessment !== undefined && !hasAssessmentData(out.assessment)) {
    delete out.assessment;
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
  if (key === 'assessment') {
    const cleanedVal = stripUnquotedComment(value);
    if (cleanedVal.length > 0) {
      return 'none';
    }
    return 'assessment';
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

function parseFiniteNumber(raw: string): number | undefined {
  const trimmed = raw.trim();
  if (trimmed.length === 0) {
    return undefined;
  }
  const n = Number(trimmed);
  return Number.isFinite(n) && n >= 0 ? n : undefined;
}

function applyIndentedLine(
  trimmed: string,
  block: ActiveBlock,
  out: MutableFrontmatter,
): ActiveBlock {
  if (block === 'tags' && trimmed.startsWith('-')) {
    const tag = unquoteYamlScalar(trimmed.slice(1));
    if (tag.length > 0) {
      out.tags.push(tag);
    }
    return block;
  }

  if (block === 'sources') {
    applySourceLine(trimmed, out);
    return block;
  }

  if (block === 'assessment' || block === 'assessment_cartridges') {
    return applyAssessmentLine(trimmed, block, out);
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
  return block;
}

function applyAssessmentLine(
  trimmed: string,
  block: 'assessment' | 'assessment_cartridges',
  out: MutableFrontmatter,
): 'assessment' | 'assessment_cartridges' {
  out.assessment ??= { cartridges: [] };
  const target = out.assessment;
  if (trimmed.startsWith('-')) {
    if (block === 'assessment_cartridges') {
      const item = unquoteYamlScalar(stripUnquotedComment(trimmed.slice(1)));
      if (item.length > 0) {
        target.cartridges.push(item);
      }
    }
    return block;
  }

  const colonIdx = trimmed.indexOf(':');
  if (colonIdx <= 0) {
    return 'assessment';
  }
  const subKey = trimmed.slice(0, colonIdx).trim();
  const rawVal = stripUnquotedComment(trimmed.slice(colonIdx + 1));
  if (subKey === 'cartridges') {
    if (rawVal.startsWith('[') && rawVal.endsWith(']')) {
      target.cartridges.push(...parseInlineArray(rawVal));
      return 'assessment';
    }
    return 'assessment_cartridges';
  }

  const val = unquoteYamlScalar(rawVal);
  if (val.length === 0) {
    return 'assessment';
  }
  switch (subKey) {
    case 'completed_at':
      target.completed_at = val;
      break;
    case 'platform':
      target.platform = val;
      break;
    case 'provider':
      target.provider = val;
      break;
    case 'model':
      target.model = val;
      break;
    case 'cartridge_mode':
      target.cartridge_mode = val;
      break;
    case 'overall_ms': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.overall_ms = n;
      break;
    }
    case 'inference_ms': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.inference_ms = n;
      break;
    }
    case 'decode_tok_s': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.decode_tok_s = n;
      break;
    }
    case 'avg_ttft_ms': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.avg_ttft_ms = n;
      break;
    }
    case 'turns': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.turns = n;
      break;
    }
    case 'context_prefix_tokens': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.context_prefix_tokens = n;
      break;
    }
    case 'peak_prompt_tokens': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.peak_prompt_tokens = n;
      break;
    }
    case 'total_completion_tokens': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.total_completion_tokens = n;
      break;
    }
    case 'peak_vram_mib': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.peak_vram_mib = n;
      break;
    }
    case 'estimated_cost_usd': {
      const n = parseFiniteNumber(val);
      if (n !== undefined) target.estimated_cost_usd = n;
      break;
    }
    default:
      break;
  }
  return 'assessment';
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
