/**
 * GFM + footnote Markdown rendering, pure POSIX relative `.md` link rewriting,
 * heading TOC extraction, and strict DOMPurify HTML sanitization.
 */

import DOMPurify from 'dompurify';
import { Marked, type Tokens } from 'marked';
import markedFootnote from 'marked-footnote';
import * as v from 'valibot';
import { invariant } from '#lib/assert.ts';
import { type CorpusPath, CorpusPathSchema } from '#lib/schemas.ts';

/** Extracted heading anchor for the document reader's sticky right-rail TOC. */
export interface TocHeading {
  readonly id: string;
  readonly level: number;
  readonly text: string;
}

/** Sanitized rendered Markdown HTML and heading table of contents. */
export interface RenderedMarkdown {
  readonly html: string;
  readonly headings: readonly TocHeading[];
}

const EXTERNAL_SCHEME_RE = /^(?:https?|mailto):/i;
const ANY_SCHEME_RE = /^[a-z][a-z0-9+.-]*:/i;

/**
 * Produces a deterministic URL-safe heading slug without empty outputs.
 * @public
 */
export function slugifyHeading(text: string): string {
  const base = text
    .toLowerCase()
    .replace(/<[^>]*>/g, '')
    .replace(/[^a-z0-9\s-]/g, '')
    .trim()
    .replace(/\s+/g, '-');
  return base.length > 0 ? base : 'section';
}

/**
 * Resolves a relative `.md` Markdown link against `currentPath` using pure POSIX normalization,
 * returning an internal SPA route `/doc/<normalized>[#fragment]` or `null` when not a valid
 * internal corpus Markdown link (for example, external URLs or paths escaping root).
 * @public
 */
export function resolveCorpusLink(currentPath: CorpusPath, href: string): string | null {
  invariant(currentPath.endsWith('.md'), 'currentPath must be a normalized .md CorpusPath');
  const trimmed = href.trim();
  if (
    trimmed.length === 0 ||
    trimmed.startsWith('#') ||
    trimmed.startsWith('//') ||
    ANY_SCHEME_RE.test(trimmed)
  ) {
    return null;
  }

  const hashIdx = trimmed.indexOf('#');
  const rawBeforeHash = hashIdx >= 0 ? trimmed.slice(0, hashIdx) : trimmed;
  const fragment = hashIdx >= 0 ? trimmed.slice(hashIdx) : '';
  const queryIdx = rawBeforeHash.indexOf('?');
  const rawPath = queryIdx >= 0 ? rawBeforeHash.slice(0, queryIdx) : rawBeforeHash;

  if (!rawPath.endsWith('.md') || rawPath.startsWith('/')) {
    return null;
  }

  const baseSegments = currentPath.split('/').slice(0, -1);
  const resolvedSegments = normalizePosixSegments(baseSegments, rawPath.split('/'));
  if (resolvedSegments === null) {
    return null;
  }

  const candidate = resolvedSegments.join('/');
  const checked = v.safeParse(CorpusPathSchema, candidate);
  if (!checked.success) {
    return null;
  }
  const encoded = checked.output
    .split('/')
    .map((seg) => encodeURIComponent(seg))
    .join('/');
  return `/doc/${encoded}${fragment}`;
}

function normalizePosixSegments(
  baseSegments: readonly string[],
  relativeSegments: readonly string[],
): string[] | null {
  const stack = [...baseSegments];
  for (const segment of relativeSegments) {
    if (segment === '' || segment === '.') {
      continue;
    }
    if (segment === '..') {
      if (stack.length === 0) {
        return null;
      }
      stack.pop();
      continue;
    }
    stack.push(segment);
  }
  return stack.length > 0 ? stack : null;
}

function escapeHtmlAttr(value: string): string {
  return value
    .replaceAll('&', '&amp;')
    .replaceAll('"', '&quot;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;');
}

function stripTags(html: string): string {
  return html.replace(/<[^>]*>/g, '').trim();
}

export const SAFE_HREF_RE = /^(?:(?:https?|mailto):|\/doc\/|#)/i;
export const SAFE_IMG_SRC_RE = /^https?:/i;
let purifyHookRegistered = false;

function ensurePurifyLinkSecurityHook(): void {
  if (purifyHookRegistered) {
    return;
  }
  purifyHookRegistered = true;
  DOMPurify.addHook('afterSanitizeAttributes', (node) => {
    if (node.tagName === 'A') {
      const href = node.getAttribute('href');
      if (href !== null && !SAFE_HREF_RE.test(href.trim())) {
        node.removeAttribute('href');
      }
      if (node.getAttribute('target') === '_blank') {
        node.setAttribute('rel', 'noopener noreferrer');
      }
    }
    if (node.tagName === 'IMG') {
      const src = node.getAttribute('src');
      if (src !== null && !SAFE_IMG_SRC_RE.test(src.trim())) {
        node.removeAttribute('src');
      }
    }
  });
}

function createMarkdownParser(currentPath: CorpusPath, headings: TocHeading[]): Marked {
  const slugCounts = new Map<string, number>();
  const marked = new Marked({ gfm: true, breaks: false });
  marked.use(
    markedFootnote({
      description: 'Sources & footnotes',
      backRefLabel: 'Back to reference {0}',
    }),
  );

  marked.use({
    renderer: {
      heading(token: Tokens.Heading): string {
        const rendered = this.parser.parseInline(token.tokens);
        const plain = stripTags(rendered);
        const base = slugifyHeading(plain);
        const seen = slugCounts.get(base) ?? 0;
        slugCounts.set(base, seen + 1);
        const id = seen === 0 ? base : `${base}-${seen + 1}`;
        if (token.depth <= 4) {
          headings.push({ id, level: token.depth, text: plain });
        }
        return `<h${token.depth} id="${escapeHtmlAttr(id)}">${rendered}</h${token.depth}>\n`;
      },
      table(token: Tokens.Table): string {
        const headerHtml = token.header
          .map((cell) => {
            const align = cell.align ? ` align="${cell.align}"` : '';
            return `<th${align}>${this.parser.parseInline(cell.tokens)}</th>`;
          })
          .join('');
        const bodyHtml = token.rows
          .map((row) => {
            const cells = row
              .map((cell) => {
                const align = cell.align ? ` align="${cell.align}"` : '';
                return `<td${align}>${this.parser.parseInline(cell.tokens)}</td>`;
              })
              .join('');
            return `<tr>${cells}</tr>`;
          })
          .join('');
        return `<div class="table-wrap" tabindex="0"><table><thead><tr>${headerHtml}</tr></thead><tbody>${bodyHtml}</tbody></table></div>\n`;
      },
      link(token: Tokens.Link): string {
        const label = this.parser.parseInline(token.tokens);
        const titleAttr = token.title ? ` title="${escapeHtmlAttr(token.title)}"` : '';
        const internal = resolveCorpusLink(currentPath, token.href);
        if (internal !== null) {
          return `<a href="${escapeHtmlAttr(internal)}"${titleAttr}>${label}</a>`;
        }
        if (token.href.startsWith('#')) {
          return `<a href="${escapeHtmlAttr(token.href)}"${titleAttr}>${label}</a>`;
        }
        if (EXTERNAL_SCHEME_RE.test(token.href)) {
          return `<a href="${escapeHtmlAttr(token.href)}" target="_blank" rel="noopener noreferrer"${titleAttr}>${label}</a>`;
        }
        return `<span>${label}</span>`;
      },
    },
  });
  return marked;
}

function sanitizeRenderedHtml(rawHtml: string): string {
  invariant(typeof DOMPurify.sanitize === 'function', 'DOMPurify requires an active DOM');
  ensurePurifyLinkSecurityHook();
  return DOMPurify.sanitize(rawHtml, {
    FORBID_TAGS: [
      'script',
      'iframe',
      'object',
      'embed',
      'form',
      'input',
      'textarea',
      'select',
      'button',
      'style',
      'link',
      'meta',
      'base',
    ],
    FORBID_ATTR: ['style', 'srcdoc'],
    ADD_ATTR: [
      'target',
      'rel',
      'tabindex',
      'aria-label',
      'aria-describedby',
      'data-footnote-ref',
      'data-footnote-backref',
    ],
    // Allow http(s)/mailto, `/doc/` routes, and colon-free attributes (`target`, `rel`, `tabindex`);
    // `afterSanitizeAttributes` additionally restricts `<a href>` to `SAFE_HREF_RE` and `<img src>` to `SAFE_IMG_SRC_RE`.
    ALLOWED_URI_REGEXP: /^(?:(?:https?|mailto):|\/doc\/|[^:]*$)/i,
  });
}

/**
 * Renders GFM Markdown + OKF `[^label]` footnotes into strictly sanitized HTML,
 * wrapping tables in `<div class="table-wrap" tabindex="0">` and rewriting internal `.md` links.
 *
 * Defaults to browser `DOMPurify`; SSR passes a strict server-side HTML sanitizer via `sanitize`.
 */
export function renderMarkdownDocument(
  bodyMarkdown: string,
  currentPath: CorpusPath,
  sanitize: (rawHtml: string) => string = sanitizeRenderedHtml,
): RenderedMarkdown {
  invariant(currentPath.endsWith('.md'), 'currentPath must be a valid CorpusPath');

  const headings: TocHeading[] = [];
  const marked = createMarkdownParser(currentPath, headings);
  const rawHtml = marked.parse(bodyMarkdown, { async: false });
  const sanitized = sanitize(rawHtml);

  return { html: sanitized, headings };
}
