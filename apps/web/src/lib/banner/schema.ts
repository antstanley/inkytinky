/**
 * Shared runtime Valibot schema and parser for L2a Sharp Dense ASCII mascot payloads.
 */

import * as v from 'valibot';
import { invariant } from '#lib/assert.ts';

const BannerSpanRunSchema = v.tuple([v.string(), v.nullable(v.string()), v.nullable(v.string())]);

const BannerArtAssetSchema = v.object({
  id: v.literal('l2a-sharp-ascii'),
  banner_w: v.pipe(v.number(), v.integer(), v.minValue(1)),
  banner_h: v.pipe(v.number(), v.integer(), v.minValue(1)),
  art_col_w: v.pipe(v.number(), v.integer(), v.minValue(1)),
  cols: v.pipe(v.number(), v.integer(), v.minValue(1)),
  rows: v.pipe(v.number(), v.integer(), v.minValue(1)),
  font_size_px: v.number(),
  line_height_px: v.number(),
  font_weight: v.pipe(v.number(), v.integer(), v.minValue(100)),
  data_rows: v.array(v.array(BannerSpanRunSchema)),
});

/** Approved L2a Sharp Dense ASCII mascot payload (`112×63` glyphs). */
export type BannerArtAsset = v.InferOutput<typeof BannerArtAssetSchema>;

export function parseBannerArtAsset(raw: unknown, filename: string): BannerArtAsset {
  const parsed = v.safeParse(BannerArtAssetSchema, raw);
  invariant(parsed.success, `checked-in ${filename} failed schema validation`);
  invariant(
    parsed.output.data_rows.length === parsed.output.rows,
    `${filename} row count mismatch`,
  );
  return parsed.output;
}
