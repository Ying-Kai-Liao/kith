import type { Bot, Computer } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Button } from '../../components/Controls'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModels } from '../../lib/observable'
import { useApp } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { ComputerBadge } from '../ComputerBadge'

export interface HiddenRow {
  bot: Bot
  /** The computer, only when more than one is listed. */
  computer: Computer | null
  computerName: string | null
  /** False while the host can't be reached: Unhide would only roll back. */
  canUnhide: boolean
  /** The computer's store this agent lives on (two computers can each have an agent with the same id); absent in the dev gallery. */
  host?: BotStore
}

function rowsOf(hosts: BotStore[]): HiddenRow[] {
  const many = hosts.length > 1
  return hosts.flatMap((host) =>
    host.hiddenBots.map((bot) => ({
      bot,
      computer: many ? host.computer : null,
      computerName: many ? host.hostName : null,
      canUnhide: host.connection.kind === 'online',
      host,
    })),
  )
}

/** The computers this account owns: a guest's Mac keeps its own say over its roster, so a guest gets no row. */
function useOwnedHosts() {
  const app = useApp()
  const hosts = app.computers.flatMap((c) => app.store(c.id) ?? []).filter((s) => s.isOwner)
  useModels(hosts)
  return hosts
}

/** The Chat card's row detail: how many agents are hidden from the sidebar. */
export function hiddenCaption(count: number) {
  return count === 0 ? 'None' : `${count} hidden from the sidebar`
}

/** Settings › Chat › Hidden agents. Null for an account that owns no computer. */
export function useHiddenAgents(): { count: number; hosts: BotStore[] } | null {
  const hosts = useOwnedHosts()
  return hosts.length === 0 ? null : { count: rowsOf(hosts).length, hosts }
}

/** The sheet body: every hidden agent on the owned computers, each with one Unhide (the same host field the iPhone sets). */
export function HiddenAgents({ hosts }: { hosts: BotStore[] }) {
  useModels(hosts)
  return <HiddenAgentsList rows={rowsOf(hosts)} onUnhide={(row) => row.host?.setHidden(row.bot, false)} />
}

/** The list alone (the dev gallery draws it from fixed rows). Unhide puts the agent back in the sidebar at once and the row goes. */
export function HiddenAgentsList({ rows, onUnhide }: { rows: HiddenRow[]; onUnhide: (row: HiddenRow) => void }) {
  if (rows.length === 0) {
    return (
      <VStack gap={4} className="settings-stack">
        <Text>No hidden agents.</Text>
        <Text size="caption" tone="secondary">Hide one with right-click › Hide from sidebar.</Text>
      </VStack>
    )
  }
  return (
    <VStack gap={0}>
      {rows.map((row) => (
        <HStack key={`${row.computer?.id ?? ''}/${row.bot.id}`} gap={10} className="settings-row">
          <BotAvatar bot={row.bot} size={32} animated={false} />
          <VStack grow className="settings-stack">
            <span>{row.bot.name}</span>
            {row.computerName ? (
              <HStack gap={6}>
                <ComputerBadge computer={row.computer} size={14} />
                <Text size="caption" tone="secondary">{row.computerName}</Text>
              </HStack>
            ) : null}
          </VStack>
          <Button kind="secondary" disabled={!row.canUnhide} title={row.canUnhide ? undefined : 'This computer is not reachable'} onClick={() => onUnhide(row)}>Unhide</Button>
        </HStack>
      ))}
    </VStack>
  )
}
