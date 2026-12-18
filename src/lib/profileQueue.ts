type ProfileKind = 'power' | 'fan'
type Action = () => Promise<void>

// The service serializes writes. Dispatch the first click synchronously, and retain
// only the latest pending action for each independent control while it runs.
export function createProfileQueue() {
  const pending = new Map<ProfileKind, Action>()
  let busy = false

  async function drain() {
    busy = true
    try {
      while (pending.size) {
        const [kind, run] = pending.entries().next().value!
        pending.delete(kind)
        await run()
      }
    } finally {
      busy = false
    }
  }

  return {
    submit(kind: ProfileKind, action: Action) {
      pending.delete(kind)
      pending.set(kind, action)
      if (!busy) void drain()
    },
    cancel(kind: ProfileKind) { pending.delete(kind) },
    hasPending() { return pending.size > 0 },
  }
}
