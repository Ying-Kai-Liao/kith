import type { InviteLink } from '../../shared/invite.ts'
import type { InvitePreviewContent, InvitePreviewResult } from '../../shared/invite-preview.ts'
import { decodeInviteState, paths, type InviteSealed } from '../../shared/cloud-contract.gen.ts'

// No web/config.ts here: InvitePreview.tsx is also in the Electron bundle, where __KITH_WEB__ is undefined.

const bytes = (s: string) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0))

/** Opens a sealed preview (contract InviteSealed), as DECRYPT_SRC of the /i/ page does. The token stays on this device. */
async function open(link: InviteLink, sealed: InviteSealed): Promise<InvitePreviewContent> {
  const text = new TextEncoder()
  const ikm = await crypto.subtle.importKey('raw', text.encode(link.token), 'HKDF', false, ['deriveKey'])
  const key = await crypto.subtle.deriveKey(
    { name: 'HKDF', hash: 'SHA-256', salt: text.encode(link.inviteId), info: text.encode('kith invite preview v1') },
    ikm,
    { name: 'AES-GCM', length: 256 },
    false,
    ['decrypt'],
  )
  const plain = await crypto.subtle.decrypt(
    { name: 'AES-GCM', iv: bytes(sealed.nonce), additionalData: text.encode(`${link.computerId}/${link.inviteId}`) },
    key,
    bytes(sealed.ct),
  )
  const v = JSON.parse(new TextDecoder().decode(plain)) as InvitePreviewContent
  // The owner's words are drawn as they are, so only the expected shape gets that far.
  if (typeof v.ownerName !== 'string' || !v.ownerName || !Array.isArray(v.items) || v.items.some((i) => typeof i.name !== 'string' || typeof i.line !== 'string'))
    throw new Error('shape')
  return v
}

/**
 * The public preview route: ids only, no credentials, nothing cached. Null when the cloud has no such invite or answers
 * with an error. A preview that does not open leaves the state with no content.
 */
export async function fetchInvitePreview(cloudURL: string, link: InviteLink, get: typeof fetch = fetch): Promise<InvitePreviewResult | null> {
  const url = `${cloudURL.replace(/\/$/, '')}/${paths.invitePreview(encodeURIComponent(link.computerId), encodeURIComponent(link.inviteId))}`
  const res = await get(url, { credentials: 'omit', cache: 'no-store', referrerPolicy: 'no-referrer' })
  if (!res.ok) return null
  const answer = (await res.json()) as { state?: unknown; preview?: InviteSealed | null }
  const preview = answer.preview ? await open(link, answer.preview).catch(() => null) : null
  return { state: decodeInviteState(answer.state), preview }
}

/** The preview, or null when it failed to load: a preview is a courtesy and never blocks the join. */
export async function loadPreview(load: () => Promise<InvitePreviewResult | null>): Promise<InvitePreviewResult | null> {
  try {
    return await load()
  } catch {
    return null
  }
}

/** The chat to open after a join: the first previewed item that matches a bot by name (items carry no id), else null (the chat list). */
export function pickDoneTarget(items: { name: string }[], bots: { id: string; name: string }[]): string | null {
  for (const item of items) {
    const hit = bots.find((b) => b.name.trim().toLowerCase() === item.name.trim().toLowerCase())
    if (hit) return hit.id
  }
  return null
}
