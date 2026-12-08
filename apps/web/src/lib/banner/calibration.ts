/**
 * Typed runtime-validated accessor for the Status & Diagnostics mascot (Option A: forearm calibration).
 */

import rawCalibration from '#lib/banner/mascot-calibration-l2a-data.json';
import { parseBannerArtAsset, type BannerArtAsset } from '#lib/banner/schema.ts';

/** L2a Sharp Dense ASCII diagnostics mascot grid (`112×63`, `9.5 KiB` gzip). */
export const MASCOT_CALIBRATION_L2A: BannerArtAsset = parseBannerArtAsset(
  rawCalibration,
  'mascot-calibration-l2a-data.json',
);

export const MASCOT_CALIBRATION_ALT =
  'inkytinky half-human half-machine mascot portrait in dense Nordwand Mono ASCII art using a micro-soldering stylus to calibrate glowing circuitry inside her open mechanical left forearm';
