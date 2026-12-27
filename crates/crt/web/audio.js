/**
 * BN soundpack manifest resolver, LRU Web Audio SFX player, and Range-streamed
 * BGM controller for `crt --web`.
 *
 * Uses safe fetch/Web Audio/HTMLAudioElement APIs exclusively with bounded
 * buffer caching and zero unsafe DOM sinks or inline style writes.
 */

const MAX_CACHED_BUFFERS = 64;
const SAFE_PACK_RE = /^(?!\.)[A-Za-z0-9._ @'()+-]+$/;

/** @type {ReadonlyArray<[string, string | null, ReadonlyArray<[string, string]>]>} */
const EFFECT_ALIASES = Object.freeze([
  [
    'pl_footstep',
    null,
    Object.freeze([
      ['plmove', 'walk_tarmac'],
      ['plmove', 'walk_dirt'],
      ['plmove', 'walk_grass'],
      ['plmove', 'walk_barefoot'],
    ]),
  ],
  [
    'deal_damage',
    'hurt_s',
    Object.freeze([
      ['deal_damage', 'hurt_m'],
      ['deal_damage', 'hurt_f'],
    ]),
  ],
  [
    'environment',
    'rain',
    Object.freeze([
      ['environment', 'WEATHER_RAINY'],
      ['environment', 'WEATHER_DRIZZLE'],
      ['environment', 'indoors_rain'],
    ]),
  ],
  [
    'engine_working_internal',
    null,
    Object.freeze([
      ['engine_working_internal', 'combustion'],
      ['engine_working_internal', 'electric'],
    ]),
  ],
]);

function pickVariant(variants, key) {
  if (!variants || typeof variants !== 'object' || !Object.hasOwn(variants, key)) {
    return null;
  }
  const entry = variants[key];
  if (!entry || !Array.isArray(entry.files) || entry.files.length === 0) {
    return null;
  }
  return entry;
}

/**
 * Resolves a `(id, variant)` sound cue against a compiled BN soundpack manifest.
 * @param {{ effects?: Record<string, Record<string, { volume?: number, files?: string[] }>> } | null} manifest
 * @param {string} id
 * @param {string | null | undefined} variant
 * @returns {{ volume: number, files: string[] } | null}
 */
export function resolveSoundEffect(manifest, id, variant) {
  const effects = manifest?.effects;
  if (!effects || typeof effects !== 'object' || typeof id !== 'string' || !id) {
    return null;
  }
  const wanted = typeof variant === 'string' && variant ? variant : 'default';

  if (Object.hasOwn(effects, id)) {
    const exact = pickVariant(effects[id], wanted);
    if (exact) return { volume: Number(exact.volume) || 100, files: exact.files };
    const fallbackDefault = pickVariant(effects[id], 'default');
    if (fallbackDefault) {
      return { volume: Number(fallbackDefault.volume) || 100, files: fallbackDefault.files };
    }
  }

  for (const [aliasId, aliasVariant, candidates] of EFFECT_ALIASES) {
    if (aliasId !== id) continue;
    if (aliasVariant !== null && aliasVariant !== wanted) continue;
    for (const [candId, candVariant] of candidates) {
      if (!Object.hasOwn(effects, candId)) continue;
      const hit = pickVariant(effects[candId], candVariant);
      if (hit) return { volume: Number(hit.volume) || 100, files: hit.files };
    }
  }

  if (Object.hasOwn(effects, id)) {
    const variants = effects[id];
    const keys = Object.keys(variants).sort();
    if (id === 'fire_gun') {
      const gunKey = keys.find((k) => k !== 'brass_eject' && pickVariant(variants, k) !== null);
      if (gunKey) {
        const hit = pickVariant(variants, gunKey);
        if (hit) return { volume: Number(hit.volume) || 100, files: hit.files };
      }
    }
    for (const k of keys) {
      const hit = pickVariant(variants, k);
      if (hit) return { volume: Number(hit.volume) || 100, files: hit.files };
    }
  }

  return null;
}

/**
 * Validates a soundpack id returned by server or localStorage.
 * @param {unknown} raw
 * @returns {boolean}
 */
export function isSafeSoundpackId(raw) {
  return (
    typeof raw === 'string' &&
    raw.length > 0 &&
    raw.length <= 96 &&
    !raw.includes('/') &&
    !raw.includes('\\') &&
    !raw.includes('..') &&
    SAFE_PACK_RE.test(raw)
  );
}

export class SoundPackPlayer {
  constructor() {
    /** @type {string | null} */
    this.packId = null;
    /** @type {any} */
    this.manifest = null;
    /** @type {Map<string, AudioBuffer>} */
    this.buffers = new Map();
    /** @type {Map<string, Promise<AudioBuffer | null>>} */
    this.inflight = new Map();
    /** @type {AbortController | null} */
    this.abortController = null;
    /** @type {HTMLAudioElement | null} */
    this.musicEl = null;
    /** @type {string} */
    this.musicSrc = '';
    this.lastMusicOpts = { masterVol: 50, musicEnabled: true, unlocked: false };
    this.seq = 0;
  }

  /**
   * Fetches and activates a soundpack manifest.
   * @param {string | null} packId
   */
  async load(packId) {
    if (!packId || packId === 'synth' || !isSafeSoundpackId(packId)) {
      this.stop();
      this.packId = null;
      this.manifest = null;
      this.buffers.clear();
      this.inflight.clear();
      return;
    }
    if (this.packId === packId && this.manifest) {
      this.syncMusic(this.lastMusicOpts);
      return;
    }
    this.stop();
    const mySeq = ++this.seq;
    const controller = new AbortController();
    this.abortController = controller;
    this.packId = packId;
    this.manifest = null;
    this.buffers.clear();
    this.inflight.clear();
    try {
      const res = await fetch(`/api/soundpack/${encodeURIComponent(packId)}`, {
        cache: 'no-store',
        signal: controller.signal,
      });
      if (!res.ok) return;
      const data = await res.json();
      if (mySeq !== this.seq || controller.signal.aborted) return;
      if (!data || typeof data !== 'object' || typeof data.effects !== 'object') return;
      this.manifest = data;
      this.syncMusic(this.lastMusicOpts);
    } catch {
      // Ignore abort or transient network errors; synth fallback remains active.
    }
  }

  /**
   * Resolves and plays one sound cue from the active pack. Returns `true` when
   * the cue matched a soundpack entry (even while decoding the first play).
   * @param {AudioContext | null} audioCtx
   * @param {string} id
   * @param {string | null | undefined} variant
   * @param {number} cueVol
   * @param {number} masterVol
   * @returns {boolean}
   */
  playCue(audioCtx, id, variant, cueVol, masterVol) {
    if (!this.packId || !this.manifest || !audioCtx || audioCtx.state === 'suspended') {
      return false;
    }
    if (!(masterVol > 0) || !(cueVol > 0)) {
      return true;
    }
    const effect = resolveSoundEffect(this.manifest, id, variant);
    if (!effect || effect.files.length === 0) {
      return false;
    }
    const file = effect.files[Math.floor(Math.random() * effect.files.length)];
    const gainValue = Math.max(
      0.001,
      Math.min(1, (cueVol / 100) * (effect.volume / 100) * (masterVol / 100)),
    );
    const cached = this.buffers.get(file);
    if (cached) {
      // Refresh LRU insertion order.
      this.buffers.delete(file);
      this.buffers.set(file, cached);
      this.#playBuffer(audioCtx, cached, gainValue);
      return true;
    }
    this.#fetchAndPlay(audioCtx, this.packId, file, gainValue, this.seq);
    return true;
  }

  /**
   * @param {AudioContext} audioCtx
   * @param {AudioBuffer} buffer
   * @param {number} gainValue
   */
  #playBuffer(audioCtx, buffer, gainValue) {
    try {
      const src = audioCtx.createBufferSource();
      const gain = audioCtx.createGain();
      src.buffer = buffer;
      gain.gain.value = gainValue;
      src.connect(gain);
      gain.connect(audioCtx.destination);
      src.onended = () => {
        src.disconnect();
        gain.disconnect();
      };
      src.start();
    } catch {
      // Ignore Web Audio state errors in restricted browsers.
    }
  }

  /**
   * @param {AudioContext} audioCtx
   * @param {string} packId
   * @param {string} file
   * @param {number} gainValue
   * @param {number} mySeq
   */
  #fetchAndPlay(audioCtx, packId, file, gainValue, mySeq) {
    let pending = this.inflight.get(file);
    if (!pending) {
      const signal = this.abortController?.signal;
      pending = (async () => {
        try {
          const res = await fetch(`/sound/${encodeURIComponent(packId)}/${file}`, { signal });
          if (!res.ok) return null;
          const bytes = await res.arrayBuffer();
          if (mySeq !== this.seq) return null;
          const decoded = await audioCtx.decodeAudioData(bytes);
          if (mySeq !== this.seq) return null;
          if (this.buffers.size >= MAX_CACHED_BUFFERS) {
            const oldest = this.buffers.keys().next().value;
            if (oldest !== undefined) this.buffers.delete(oldest);
          }
          this.buffers.set(file, decoded);
          return decoded;
        } catch {
          return null;
        } finally {
          if (mySeq === this.seq) this.inflight.delete(file);
        }
      })();
      this.inflight.set(file, pending);
    }
    pending.then((buffer) => {
      if (buffer && mySeq === this.seq && audioCtx.state === 'running') {
        this.#playBuffer(audioCtx, buffer, gainValue);
      }
    });
  }

  /**
   * Starts, updates, or pauses the background music stream using HTTP Range.
   * @param {{ masterVol: number, musicEnabled: boolean, unlocked: boolean }} opts
   */
  syncMusic(opts) {
    this.lastMusicOpts = {
      masterVol: Number.isFinite(opts?.masterVol) ? opts.masterVol : 50,
      musicEnabled: Boolean(opts?.musicEnabled),
      unlocked: Boolean(opts?.unlocked),
    };
    const { masterVol, musicEnabled, unlocked } = this.lastMusicOpts;
    if (!this.packId || !this.manifest || !musicEnabled || !(masterVol > 0)) {
      this.#pauseMusic();
      return;
    }
    const playlists = Array.isArray(this.manifest.playlists) ? this.manifest.playlists : [];
    const chosen =
      playlists.find((p) => p?.id === 'title' && Array.isArray(p.files) && p.files.length > 0) ??
      playlists.find((p) => Array.isArray(p?.files) && p.files.length > 0);
    if (!chosen) {
      this.#pauseMusic();
      return;
    }
    const track = chosen.files[0];
    if (!track?.file) {
      this.#pauseMusic();
      return;
    }
    const url = `/sound/${encodeURIComponent(this.packId)}/${track.file}`;
    const trackVol = Math.max(0, Math.min(1, ((Number(track.volume) || 25) / 100) * (masterVol / 100)));
    if (!unlocked) {
      return;
    }
    if (!this.musicEl) {
      if (typeof Audio !== 'function') return;
      this.musicEl = new Audio();
      this.musicEl.loop = true;
      this.musicEl.preload = 'none';
    }
    if (this.musicSrc !== url) {
      this.musicSrc = url;
      this.musicEl.src = url;
    }
    this.musicEl.volume = trackVol;
    if (this.musicEl.paused) {
      this.musicEl.play().catch(() => {
        // Autoplay restriction until next user gesture.
      });
    }
  }

  #pauseMusic() {
    if (this.musicEl && !this.musicEl.paused) {
      this.musicEl.pause();
    }
  }

  stop() {
    this.seq += 1;
    if (this.abortController) {
      this.abortController.abort();
      this.abortController = null;
    }
    this.#pauseMusic();
    this.musicSrc = '';
    if (this.musicEl) {
      this.musicEl.removeAttribute('src');
      this.musicEl.load();
    }
    this.inflight.clear();
  }
}
