// Dev-only page for New chat's model picker: the real chip and popover over fixtures, one state per `?s=` (no host).
// Taken by tools/screens.mjs for the Screens run, light and dark. Not part of the app build. Model names are samples.
import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import type { ModelSource, Stored } from '@shared/model-lists'
import { engineLogo, type ModelPick } from '@shared/model-pick'
import { SheetPage } from '../components/Overlay'
import { ModelControl } from '../views/bots/model-picker/ModelControl'
import { PlaceFolderChip } from '../views/bots/PlaceFolderPicker'
import '../views/bots/bots.css'
import '../views/bots/place-folder.css'

const state = new URLSearchParams(location.search).get('s') ?? 'open'

// As `kith engines --json` lists an engine (of which the picker reads id, name, installed and acp).
const engine = (id: string, name: string, acp = ['registry']) => ({ id, name, aliases: [], installed: true, path: `/usr/local/bin/${id}`, signed_in: null, acp, oneshot: 'acp', enforces: {}, kinds: { terminal: false, oneshot: true, chat: true } })
const engines = {
  engines: [
    engine('claude', 'Claude Code'),
    engine('codex', 'Codex'),
    engine('pi', 'Pi'),
    engine('opencode', 'OpenCode', ['local', 'registry']),
    engine('qwen', 'Qwen Code', ['local', 'registry']),
    engine('antigravity', 'Google Antigravity'),
    engine('hermes', 'Hermes Agent', ['local']),
  ],
}
// The host's `backends`, which name each engine's logo.
const backends = Object.entries({ claude: 'claude-acp', codex: 'codex-acp', pi: 'pi-acp', opencode: 'opencode', qwen: 'qwen-code', antigravity: 'antigravity-acp', hermes: null }).map(([id, registry]) => ({ id, registry }))
const levels = (...ids: string[]) => ids.map((id) => ({ id, name: id.charAt(0).toUpperCase() + id.slice(1) }))
const answer = (models: [string, string, string?][], effort: string[]) => ({
  currentModelId: models[0]?.[0] ?? null,
  effortLevels: levels(...effort),
  models: models.map(([id, name, description], i) => ({
    id,
    name,
    description: description ?? null,
    options: i === 0 && effort.length ? [{ id: 'effort', name: 'Effort', category: 'thought_level', default: 'default', fromSession: true, values: levels('default', ...effort) }] : [],
  })),
})
const answers: Record<string, unknown> = {
  codex: answer(
    [
      ['gpt-6.3-astra', 'GPT-6.3-Astra', 'Our most capable and intuitive model.'],
      ['gpt-6.2-astra', 'GPT-6.2-Astra', 'Previous generation model for complex coding and professional work.'],
      ['gpt-6.2-sol', 'GPT-6.2-Sol', 'Fast, go-to model for coding and everyday work.'],
      ['gpt-reserve', 'GPT-Reserve', 'Fast and affordable agentic coding model.'],
      ['gpt-6.1-terra', 'GPT-6.1 Terra', 'Efficient model that excels at visual understanding and computer use.'],
      ['gpt-6.1-sol', 'GPT-6.1-Sol', 'Previous generation model for coding and everyday work.'],
      ['gpt-6-astra', 'GPT-6-Astra', 'Previous generation model for complex coding and professional work.'],
      ['gpt-6-sol', 'GPT-6-Sol', 'Legacy model for coding and everyday work.'],
    ],
    ['low', 'medium', 'high', 'xhigh', 'max', 'ultra'],
  ),
  claude: answer([['fable', 'Fable 5.2'], ['opus', 'Opus 5.6'], ['sonnet', 'Sonnet 5.6'], ['haiku', 'Haiku 5.5']], ['low', 'medium', 'high', 'xhigh', 'max']),
  qwen: answer([['qwen3-coder-plus', 'Qwen3 Coder Plus'], ['qwen3-coder-flash', 'Qwen3 Coder Flash']], []),
  opencode: answer(
    [
      ['opencode/gpt-5.2-codex', 'OpenCode/GPT-5.2 Codex'],
      ['opencode/kimi-k3.1-pro', 'OpenCode/Kimi K3.1 Pro'],
      ['anthropic/claude-fable-5-2', 'Anthropic/Claude Fable 5.2'],
      ['anthropic/claude-sonnet-5-5', 'Anthropic/Claude Sonnet 5.5'],
      ['anthropic/claude-opus-4-8', 'Anthropic/Claude Opus 4.8'],
      ['openrouter/deepseek/v4-pro', 'OpenRouter/DeepSeek V4 Pro'],
    ],
    ['low', 'medium', 'high'],
  ),
  hermes: answer([], []),
}

const never = () => new Promise<never>(() => {})
const source: ModelSource = {
  engines: async () => engines,
  models: async (id) => {
    if (state === 'loading') return never()
    if (state === 'failed' && id === 'pi') throw new Error('pi exited: no API key is configured for any provider')
    if (id === 'antigravity') throw new Error('Authentication required')
    if (id === 'pi') return never()
    return answers[id] ?? never()
  },
  signedOut: async (id) => id === 'antigravity',
}

const astra: ModelPick = { engine: 'codex', model: 'gpt-6.3-astra', name: 'GPT-6.3-Astra', effort: 'high' }
const picks: Record<string, ModelPick | null> = {
  default: null,
  focus: null,
  defaultopen: null,
  long: { engine: 'opencode', model: 'openrouter/deepseek/v4-pro-preview-with-a-very-long-name:free', effort: 'xhigh' },
  failed: { engine: 'pi' },
  loading: { engine: 'opencode' },
  noeffort: { engine: 'qwen', model: 'qwen3-coder-plus', name: 'Qwen3 Coder Plus' },
  nolist: { engine: 'hermes' },
  many: { engine: 'opencode' },
}
const pick = state in picks ? picks[state]! : astra
const queries: Record<string, string> = { search: 'opus high', none: 'gpt-7-preview' }
const open = !['default', 'picked', 'long', 'focus'].includes(state)

const kept = new Map<string, string>()
const storage: Stored = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v) }
// A search draws from every list, so those states start with them cached.
if (state === 'search' || state === 'none') {
  kept.set(`kith.modelPicker.${state}.engines`, JSON.stringify(engines))
  if (state === 'none') kept.set(`kith.modelPicker.${state}.models.pi`, JSON.stringify(answers.hermes))
  for (const [id, a] of Object.entries(answers)) kept.set(`kith.modelPicker.${state}.models.${id}`, JSON.stringify(a))
}

function Scene() {
  const [value, setValue] = useState<ModelPick | null>(pick)
  return (
    <div style={{ height: '100vh', display: 'flex', flexDirection: 'column' }}>
      <SheetPage>
        <div className="compose-content">
          <div style={{ flex: 1 }} />
          <div className="model-row-chips">
            <ModelControl computer={state} source={source} logo={(id) => engineLogo(backends, id)} fallbackEngine="claude" value={value} onChange={setValue} onUsable={() => {}} onOpenChange={() => {}} storage={storage} initialOpen={open} initialQuery={queries[state] ?? ''} />
            <PlaceFolderChip folder={{ kind: 'folder', path: null, name: 'kith', inherited: true }} onClick={() => {}} />
          </div>
          <div className="compose-box">
            <textarea rows={1} placeholder="Start a quick chat" style={{ flex: 1, border: 0, background: 'none', resize: 'none', font: 'inherit' }} />
          </div>
        </div>
      </SheetPage>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(<Scene />)
