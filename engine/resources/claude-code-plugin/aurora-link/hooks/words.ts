/** Small wording helpers shared by the mod's files. */

/** The most of a listing (models, conversations) handed to Claude at once. */
const LISTING_CHARS = 12_000

/** A project's folder name, which is how a person names it. */
export function projectName(path: string): string {
  return path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path || 'Aurora'
}

export function duration(ms?: number): string {
  if (!ms) return 'a moment'
  const s = Math.round(ms / 1000)
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`
}

/** The first characters of a conversation id: enough to tell two apart. */
export function shortId(id: string): string {
  return id.slice(0, 8)
}

/** A long listing cut to size, saying how to narrow it. */
export function cut(text: string, hint: string): string {
  return text.length > LISTING_CHARS ? `${text.slice(0, LISTING_CHARS)}\n[cut] ${hint}` : text
}
