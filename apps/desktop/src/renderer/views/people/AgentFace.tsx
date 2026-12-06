import { LiveBot } from '../../components/Avatar'

/** An agent's face at rest, by its id, for rows and cards where there is no bot to hand. */
export function AgentFace({ agent, size = 28 }: { agent: string; size?: number }) {
  return (
    <span className="people-agent-face" style={{ width: size, height: size }}>
      <LiveBot face={{ kind: 'crew', name: agent }} color="" size={size} id={agent} animated={false} />
    </span>
  )
}
