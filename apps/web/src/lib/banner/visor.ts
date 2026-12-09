/**
 * Typed runtime-validated accessor for the Search workspace mascot (Option D: HUD optic visor & wrist servo).
 */

import rawVisor from '#lib/banner/mascot-visor-l2a-data.json';
import { parseBannerArtAsset, type BannerArtAsset } from '#lib/banner/schema.ts';

/** L2a Sharp Dense ASCII search mascot grid (`112×63`, `11.0 KiB` gzip). */
export const MASCOT_VISOR_L2A: BannerArtAsset = parseBannerArtAsset(
  rawVisor,
  'mascot-visor-l2a-data.json',
);

export const MASCOT_VISOR_ALT =
  'inkytinky half-human half-machine mascot portrait in dense Nordwand Mono ASCII art wearing a translucent cyan optic visor while using precision tweezers to tune the open wrist mechanism of her bionic hand';
