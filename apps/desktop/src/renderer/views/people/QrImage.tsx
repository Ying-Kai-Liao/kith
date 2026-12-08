import { useEffect, useState } from 'react'
import QRCode from 'qrcode'

// Reopening a sheet draws the same code again: keep the generated image so it is there on the first render.
const made = new Map<string, string>()

/** A QR code of `value`, drawn on a white square so a camera reads it in either appearance. `face` sits in the middle. */
export function QrImage({ value, size = 196, label, face }: { value: string; size?: number; label: string; face?: React.ReactNode }) {
  const key = `${face ? 'H' : 'M'}|${size}|${value}`
  const [got, setGot] = useState<{ key: string; url: string } | null>(null)
  const src = made.get(key) ?? (got?.key === key ? got.url : null)
  useEffect(() => {
    if (made.has(key)) return
    let live = true
    // High correction when a face covers the middle; the link stays on screen only.
    void QRCode.toDataURL(value, { errorCorrectionLevel: face ? 'H' : 'M', margin: 0, width: size * 2, color: { dark: '#000000', light: '#ffffff' } }).then((url) => {
      if (made.size > 20) made.clear()
      made.set(key, url)
      if (live) setGot({ key, url })
    }, () => {})
    return () => { live = false }
  }, [key, value, size, face])
  return (
    <span className="people-qr" style={{ width: size, height: size }}>
      {src ? <img src={src} alt={label} width={size} height={size} /> : null}
      {src && face ? <span className="people-qr-face">{face}</span> : null}
    </span>
  )
}
