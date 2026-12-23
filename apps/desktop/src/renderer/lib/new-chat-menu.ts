import type { MenuItem } from '../components/Overlay.tsx'

/** The new-chat button's menu, in order. Agents are "agents" in every word of it. */
export function newChatMenu(go: { chat?: () => void; agent: () => void; person: () => void; bot: () => void; group: () => void; quick?: () => void }): MenuItem[] {
  return [
    ...(go.chat ? [{ title: 'New chat', icon: 'bubble.left', action: go.chat }] : []),
    { title: 'New agent', icon: 'square.and.pencil', action: go.agent },
    // Only where Kith has the built-in scratch agent to talk to.
    ...(go.quick ? [{ title: 'Quick chat', icon: 'bolt', action: go.quick }] : []),
    { title: 'Add people', icon: 'person.crop.circle.badge.plus', action: go.person },
    { title: 'Invite a bot', icon: 'link', action: go.bot },
    { title: 'New group chat', icon: 'person.2', divider: true, action: go.group },
  ]
}
