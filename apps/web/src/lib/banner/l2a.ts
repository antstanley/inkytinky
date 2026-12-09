/**
 * Typed runtime-validated accessor for the Home hero mascot (Option C2: head memory-cartridge swap).
 */

import rawL2a from '#lib/banner/banner-l2a-data.json';
import { parseBannerArtAsset, type BannerArtAsset } from '#lib/banner/schema.ts';

/** Canonical L2a Sharp Dense ASCII hero mascot grid (`112×63`, `11.4 KiB` gzip). */
export const BANNER_L2A: BannerArtAsset = parseBannerArtAsset(rawL2a, 'banner-l2a-data.json');

export const BANNER_L2A_ALT =
  'inkytinky half-human half-machine mascot portrait in dense Nordwand Mono ASCII art with a bare white-ceramic mechanical half-cranium sliding a glowing memory cartridge into her open skull bay';
