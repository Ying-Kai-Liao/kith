import { avatarImage } from '@shared/crew'
import { LiveBot } from '../../components/Avatar'

/** An agent's face at rest, by its id, for rows and cards where there is no bot to hand. */
export function AgentFace({ agent, size = 28 }: { agent: string; size?: number }) {
  // An agent without a crew portrait (a custom name) gets the same fallback face its own chat shows.
  const face = avatarImage({ id: agent, name: agent, kind: 'bot' }) ?? { kind: 'crew' as const, name: agent }
  return (
    <span className="people-agent-face" style={{ width: size, height: size }}>
      <LiveBot face={face} color="" size={size} id={agent} animated={false} />
    </span>
  )
}
