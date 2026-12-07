import { useEffect, useState } from 'react'
import QRCode from 'qrcode'

/** A QR code of `value`, drawn on a white square so a camera reads it in either appearance. `face` sits in the middle. */
export function QrImage({ value, size = 196, label, face }: { value: string; size?: number; label: string; face?: React.ReactNode }) {
  const [src, setSrc] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    // High correction when a face covers the middle; the link stays on screen only.
    void QRCode.toDataURL(value, { errorCorrectionLevel: face ? 'H' : 'M', margin: 0, width: size * 2, color: { dark: '#000000', light: '#ffffff' } }).then((url) => live && setSrc(url), () => {})
    return () => { live = false }
  }, [value, size, face])
  return (
    <span className="people-qr" style={{ width: size, height: size }}>
      {src ? <img src={src} alt={label} width={size} height={size} /> : null}
      {src && face ? <span className="people-qr-face">{face}</span> : null}
    </span>
  )
}
