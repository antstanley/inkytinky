/**
 * Server-side Markdown rendering backed by `sanitize-html` (pure JS, zero `jsdom` or `require(esm)`
 * issues on AWS Lambda `nodejs24.x`) enforcing the exact same allowlist, link security rules,
 * tables, footnotes, and TOC headings as browser-side DOMPurify rendering.
 */

import sanitizeHtml from 'sanitize-html';
import {
  type RenderedMarkdown,
  SAFE_HREF_RE,
  SAFE_IMG_SRC_RE,
  renderMarkdownDocument,
} from '#lib/markdown/render.ts';
import type { CorpusPath } from '#lib/schemas.ts';

const SERVER_ALLOWED_TAGS: string[] = [
  'h1',
  'h2',
  'h3',
  'h4',
  'h5',
  'h6',
  'p',
  'br',
  'hr',
  'blockquote',
  'pre',
  'code',
  'ul',
  'ol',
  'li',
  'dl',
  'dt',
  'dd',
  'table',
  'thead',
  'tbody',
  'tfoot',
  'tr',
  'th',
  'td',
  'div',
  'span',
  'section',
  'a',
  'strong',
  'b',
  'em',
  'i',
  'del',
  's',
  'sub',
  'sup',
  'kbd',
  'mark',
  'abbr',
  'details',
  'summary',
  'img',
];

const SERVER_SANITIZE_OPTIONS: sanitizeHtml.IOptions = {
  allowedTags: SERVER_ALLOWED_TAGS,
  allowedAttributes: {
    '*': ['id', 'class', 'title', 'tabindex', 'aria-label', 'aria-describedby', 'aria-hidden'],
    a: ['href', 'target', 'rel', 'data-footnote-ref', 'data-footnote-backref'],
    img: ['src', 'alt', 'width', 'height'],
    th: ['align', 'scope', 'colspan', 'rowspan'],
    td: ['align', 'colspan', 'rowspan'],
    ol: ['start'],
    section: ['data-footnotes'],
  },
  allowedSchemes: ['http', 'https', 'mailto'],
  allowedSchemesByTag: {
    img: ['http', 'https'],
  },
  allowProtocolRelative: false,
  disallowedTagsMode: 'discard',
  transformTags: {
    a: (tagName, attribs) => {
      const next = { ...attribs };
      if (next['href'] !== undefined && !SAFE_HREF_RE.test(next['href'].trim())) {
        delete next['href'];
      }
      if (next['target'] === '_blank') {
        next['rel'] = 'noopener noreferrer';
      }
      return { tagName, attribs: next };
    },
    img: (tagName, attribs) => {
      const next = { ...attribs };
      if (next['src'] !== undefined && !SAFE_IMG_SRC_RE.test(next['src'].trim())) {
        delete next['src'];
      }
      return { tagName, attribs: next };
    },
  },
};

function sanitizeServerHtml(rawHtml: string): string {
  return sanitizeHtml(rawHtml, SERVER_SANITIZE_OPTIONS);
}

/**
 * Renders GFM Markdown + OKF footnotes on the server using the shared parser and strict
 * `sanitize-html` allowlist matching browser DOMPurify rules.
 */
export function renderServerMarkdownDocument(
  bodyMarkdown: string,
  currentPath: CorpusPath,
): RenderedMarkdown {
  return renderMarkdownDocument(bodyMarkdown, currentPath, sanitizeServerHtml);
}
