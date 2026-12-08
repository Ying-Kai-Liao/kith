# Sign-in, second pass

Made-up notes for a page-host test: headings, a table, code and one diagram.

## What changed

- Codes expire after **10 minutes**, not 30.
- A wrong code three times locks the address for 15 minutes.
- The email says which device asked. See [the old notes](https://example.com/notes).

## Limits

| Limit | Before | Now |
|---|---:|---:|
| Code lifetime | 30 min | 10 min |
| Tries per code | 5 | 3 |
| Lockout | none | 15 min |

## The check

```ts
export function checkCode(stored: Code, typed: string, now: number): Result {
  if (now > stored.expiresAt) return { ok: false, reason: "expired" };
  // Compare in constant time so the timing leaks nothing.
  const same = timingSafeEqual(hash(typed), stored.hash);
  return same ? { ok: true } : { ok: false, reason: "wrong", triesLeft: stored.tries - 1 };
}
```

## The flow

```mermaid
sequenceDiagram
  participant P as Phone
  participant A as Auth API
  participant M as Mail
  P->>A: Ask for a code
  A->>M: Send code (10 min)
  M-->>P: Email with code
  P->>A: Type code
  alt right code
    A-->>P: Signed in
  else wrong three times
    A-->>P: Locked for 15 min
  end
```

> Open question: should a lockout email the owner? Leaning yes.
