/**
 * Typed runtime-validated accessor for the approved L2a Sharp Dense ASCII hero banner payload.
 */

import * as v from 'valibot';
import { invariant } from '#lib/assert.ts';
import rawL2a from '#lib/banner/banner-l2a-data.json';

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

/** Approved L2a Sharp Dense ASCII banner payload (`112×63` glyphs on `1360×440`). */
type BannerArtAsset = v.InferOutput<typeof BannerArtAssetSchema>;

const parsed = v.safeParse(BannerArtAssetSchema, rawL2a);
invariant(parsed.success, 'checked-in banner-l2a-data.json failed schema validation');
invariant(parsed.output.data_rows.length === parsed.output.rows, 'L2a row count mismatch');

/** Canonical L2a Sharp Dense ASCII banner grid (`10.5 KiB` gzip). */
export const BANNER_L2A: BannerArtAsset = parsed.output;
