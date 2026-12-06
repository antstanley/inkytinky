/**
 * Pure-JS BLAKE3 digest computation and verification against `okf-search` `source_hash`
 * (`blake3:<64-lowercase-hex>`) using audited `@noble/hashes/blake3.js`.
 */

import { blake3 } from '@noble/hashes/blake3.js';
import { bytesToHex } from '@noble/hashes/utils.js';
import * as v from 'valibot';
import { invariant } from '#lib/assert.ts';
import { type ContentHash, ContentHashSchema } from '#lib/schemas.ts';

/** Verification outcome displayed in the Document Reader provenance banner. */
type IntegrityStatus = 'verified' | 'mismatch' | 'archival_unindexed';

/** Result of comparing downloaded Markdown bytes against an optional indexed `source_hash`. */
export interface IntegrityVerification {
  readonly status: IntegrityStatus;
  readonly computed_hash: ContentHash;
  readonly expected_hash: ContentHash | null;
}

const BLAKE3_PREFIX = 'blake3:';
const BLAKE3_FULL_LENGTH = 71;

/**
 * Computes the canonical `blake3:<64-lowercase-hex>` digest of raw UTF-8 document bytes.
 * @public
 */
export function computeBlake3Hash(bytes: Uint8Array): ContentHash {
  invariant(bytes instanceof Uint8Array, 'BLAKE3 input must be a Uint8Array');
  const hex = bytesToHex(blake3(bytes));
  const full = `${BLAKE3_PREFIX}${hex}`;
  invariant(full.length === BLAKE3_FULL_LENGTH, 'BLAKE3 formatted digest must be 71 chars');
  const parsed = v.parse(ContentHashSchema, full);
  return parsed;
}

/**
 * Verifies raw Markdown bytes against `expectedHash` from the active search index.
 *
 * - Returns `'verified'` when `expectedHash` matches byte-for-byte.
 * - Returns `'mismatch'` when `expectedHash` is present and differs (caller MUST withhold prose).
 * - Returns `'archival_unindexed'` when `expectedHash` is absent (S3 archival note outside Tier 3/4).
 */
export function verifyContentHash(
  bytes: Uint8Array,
  expectedHash: string | null | undefined,
): IntegrityVerification {
  const computed = computeBlake3Hash(bytes);
  if (expectedHash === null || expectedHash === undefined || expectedHash.length === 0) {
    return {
      status: 'archival_unindexed',
      computed_hash: computed,
      expected_hash: null,
    };
  }

  const parsedExpected = v.safeParse(ContentHashSchema, expectedHash);
  if (!parsedExpected.success) {
    return {
      status: 'mismatch',
      computed_hash: computed,
      expected_hash: null,
    };
  }

  const verified = computed === parsedExpected.output;
  invariant(
    verified || computed !== parsedExpected.output,
    'digest comparison must be deterministic',
  );
  return {
    status: verified ? 'verified' : 'mismatch',
    computed_hash: computed,
    expected_hash: parsedExpected.output,
  };
}
