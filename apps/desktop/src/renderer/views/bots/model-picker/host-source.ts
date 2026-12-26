import type { ModelSource } from '@shared/model-lists'
import type { BotStore } from '../../../store/bot-store'
import type { AgentAuth } from '../../marketplace/market-models'

/** The picker's data from the computer in view. Listing a list starts that engine there, so it can take minutes. */
export function hostModelSource(store: BotStore): ModelSource {
  return {
    engines: () => store.ready().then((c) => c.kithEngines()),
    models: (backend) => store.ready().then((c) => c.call('agentModels', { backend }, 300_000)),
    signedOut: (backend) => store.ready().then((c) => c.call<AgentAuth>('agentAuth', { backend }, 300_000)).then((a) => a.signedIn === false),
  }
}
