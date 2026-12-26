import { useEffect, useState, useSyncExternalStore } from 'react'
import { ModelLists, type ListsSnapshot, type ModelSource, type Stored } from '@shared/model-lists'
import { parsePick, type ModelPick } from '@shared/model-pick'

/** One cache per computer for the life of the window, so switching computers never shows or reloads another's. */
const byComputer = new Map<string, ModelLists>()

export function useModelLists(computer: string, source: ModelSource, storage: Stored = localStorage): [ModelLists, ListsSnapshot] {
  let lists = byComputer.get(computer)
  if (!lists) byComputer.set(computer, (lists = new ModelLists(computer, source, storage)))
  lists.use(source)
  return [lists, useSyncExternalStore(lists.subscribe, lists.get)]
}

/** The last pick on this computer, kept in the app: a per-chat choice, not the host's policy. */
export function useRememberedPick(computer: string, storage: Stored = localStorage): [ModelPick | null, (pick: ModelPick | null) => void] {
  const key = `kith.modelPicker.${computer}.pick`
  const read = () => {
    try {
      return parsePick(storage.getItem(key))
    } catch {
      return null
    }
  }
  const [state, setState] = useState(() => ({ key, pick: read() }))
  useEffect(() => {
    if (state.key !== key) setState({ key, pick: read() })
  }, [key])
  const set = (pick: ModelPick | null) => {
    setState({ key, pick })
    try {
      storage.setItem(key, JSON.stringify(pick))
    } catch {
      // A full storage only costs the next New chat its pre-fill.
    }
  }
  return [state.key === key ? state.pick : read(), set]
}
