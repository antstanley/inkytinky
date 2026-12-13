/**
 * Lazy-loaded, deterministic diverse cyberpunk mascot picker.
 *
 * Uses FNV-1a 32-bit hashing so every project slug or corpus document path gets
 * a consistent, organically varied avatar from the 10 global cyberpunk mascots
 * while dynamically code-splitting each ~8 KiB gzip JSON payload on demand
 * (zero extra bytes on the Home `/` route).
 */

import { type BannerArtAsset, parseBannerArtAsset } from '#lib/banner/schema.ts';

export type DiverseMascotId =
  | 'tokyo'
  | 'lagos'
  | 'delhi'
  | 'rio'
  | 'london'
  | 'shanghai'
  | 'sydney'
  | 'cdmx'
  | 'nairobi'
  | 'istanbul';

export interface DiverseMascotMeta {
  readonly id: DiverseMascotId;
  readonly name: string;
  readonly city: string;
  readonly badge: string;
  readonly accentHex: string;
  readonly alt: string;
}

export interface LoadedDiverseMascot extends DiverseMascotMeta {
  readonly art: BannerArtAsset;
}

const DIVERSE_MASCOT_META: readonly DiverseMascotMeta[] = [
  {
    id: 'tokyo',
    name: 'Tokyo Nights',
    city: 'Tokyo',
    badge: 'TOKYO · NEON-JACK',
    accentHex: '#e06ca8',
    alt: 'Non-binary East Asian Tokyo cyberpunk runner in dense Nordwand Mono ASCII art with glowing cyan-magenta neural visor and optical jack',
  },
  {
    id: 'lagos',
    name: 'Afropunk Lagos',
    city: 'Lagos',
    badge: 'LAGOS · AFROPUNK',
    accentHex: '#e0be72',
    alt: 'Black woman Afrofuturist Lagos cyber-engineer in dense Nordwand Mono ASCII art with gold fiber-optic locs and cyan facial circuits',
  },
  {
    id: 'delhi',
    name: 'Delhi Tech-Mystic',
    city: 'Delhi',
    badge: 'DELHI · AJNA-TECH',
    accentHex: '#e8a848',
    alt: 'South Asian man Delhi cyberpunk sage in dense Nordwand Mono ASCII art with saffron third-eye optic lens and teal mandala circuitry',
  },
  {
    id: 'rio',
    name: 'Rio Latin Heat',
    city: 'Rio de Janeiro',
    badge: 'RIO · SOLAR-HEAT',
    accentHex: '#e26470',
    alt: 'Gender-non-conforming Afro-Latine Rio cyberpunk street engineer in dense Nordwand Mono ASCII art with turquoise waveform visor and coral bionic rig',
  },
  {
    id: 'london',
    name: 'London Rain-Punk',
    city: 'London',
    badge: 'LONDON · RAIN-PUNK',
    accentHex: '#7ecfa4',
    alt: 'Masculine-presenting Black British London cyberpunk hacker in dense Nordwand Mono ASCII art with emerald monocle HUD and braided collar cables',
  },
  {
    id: 'shanghai',
    name: 'Shanghai Jade Circuit',
    city: 'Shanghai',
    badge: 'SHANGHAI · JADE-GRID',
    accentHex: '#6cd6a8',
    alt: 'East Asian woman Shanghai cyber-architect in dense Nordwand Mono ASCII art with twin jade hairpin antennas and floating holo-grid cube',
  },
  {
    id: 'sydney',
    name: 'Sydney Harbor Solaris',
    city: 'Sydney',
    badge: 'SYDNEY · SONAR-FIN',
    accentHex: '#5c9ce6',
    alt: 'Non-binary Pacific Islander / Indigenous Australian Sydney ocean-tech cyberpunk diver in dense Nordwand Mono ASCII art with sonar goggles and seafoam neck fins',
  },
  {
    id: 'cdmx',
    name: 'CDMX Neon Calavera',
    city: 'Mexico City',
    badge: 'CDMX · CALAVERA',
    accentHex: '#f09a42',
    alt: 'Latine woman Mexico City cyber-alchemist in dense Nordwand Mono ASCII art with marigold LED braided crown and porcelain-cyan filigree bionics',
  },
  {
    id: 'nairobi',
    name: 'Nairobi Solar-Synth',
    city: 'Nairobi',
    badge: 'NAIROBI · SOLAR-SYNTH',
    accentHex: '#a884f0',
    alt: 'Young East African man Nairobi kinetic synth-engineer in dense Nordwand Mono ASCII art with copper neural traces and violet floating synth core',
  },
  {
    id: 'istanbul',
    name: 'Crossroads Synth-Nomad',
    city: 'Istanbul',
    badge: 'ISTANBUL · PRISM-NOMAD',
    accentHex: '#e6a498',
    alt: 'Androgynous Middle Eastern / Mediterranean cyber-nomad in dense Nordwand Mono ASCII art with metallic hood and rose-gold prism eye array',
  },
];

const META_BY_ID = new Map<DiverseMascotId, DiverseMascotMeta>(
  DIVERSE_MASCOT_META.map((m) => [m.id, m]),
);

const LOADERS: Readonly<Record<DiverseMascotId, () => Promise<{ default: unknown }>>> = {
  tokyo: () => import('#lib/banner/mascot-tokyo-l2a-data.json'),
  lagos: () => import('#lib/banner/mascot-lagos-l2a-data.json'),
  delhi: () => import('#lib/banner/mascot-delhi-l2a-data.json'),
  rio: () => import('#lib/banner/mascot-rio-l2a-data.json'),
  london: () => import('#lib/banner/mascot-london-l2a-data.json'),
  shanghai: () => import('#lib/banner/mascot-shanghai-l2a-data.json'),
  sydney: () => import('#lib/banner/mascot-sydney-l2a-data.json'),
  cdmx: () => import('#lib/banner/mascot-cdmx-l2a-data.json'),
  nairobi: () => import('#lib/banner/mascot-nairobi-l2a-data.json'),
  istanbul: () => import('#lib/banner/mascot-istanbul-l2a-data.json'),
};

const artCache = new Map<DiverseMascotId, Promise<BannerArtAsset>>();

/** Deterministic FNV-1a + Murmur3 finalizer returning one of the 10 diverse mascots. */
export function pickDiverseMascotMeta(seed: string): DiverseMascotMeta {
  const normalized = seed.trim().toLowerCase();
  let hash = (0x811c9dc5 ^ 42) >>> 0;
  for (let i = 0; i < normalized.length; i += 1) {
    hash ^= normalized.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  hash ^= hash >>> 16;
  hash = Math.imul(hash, 0x85ebca6b);
  hash ^= hash >>> 13;
  hash = Math.imul(hash, 0xc2b2ae35);
  hash ^= hash >>> 16;
  const idx = (hash >>> 0) % DIVERSE_MASCOT_META.length;
  return DIVERSE_MASCOT_META[idx] ?? DIVERSE_MASCOT_META[0]!;
}

/** Returns metadata for a specific diverse mascot ID. */
export function getDiverseMascotMeta(id: DiverseMascotId): DiverseMascotMeta {
  return META_BY_ID.get(id) ?? DIVERSE_MASCOT_META[0]!;
}

/** Lazily loads and caches the parsed `BannerArtAsset` for a diverse mascot ID. */
export async function loadDiverseMascot(id: DiverseMascotId): Promise<LoadedDiverseMascot> {
  const meta = getDiverseMascotMeta(id);
  let pending = artCache.get(id);
  if (pending === undefined) {
    pending = LOADERS[id]().then((mod) =>
      parseBannerArtAsset(mod.default, `mascot-${id}-l2a-data.json`),
    );
    artCache.set(id, pending);
  }
  const art = await pending;
  return { ...meta, art };
}
