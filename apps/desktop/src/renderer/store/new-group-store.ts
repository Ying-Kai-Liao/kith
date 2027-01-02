import type { CreatedInvite, Person, Role } from '@shared/people'
import type { RoomAgent } from '@shared/room-people'
import { joiningOf, rolesToGive, type Joining } from '@shared/new-group'
import { HostError } from '../client/host-client'
import { Observable } from '../lib/observable'
import type { BotStore } from './bot-store'
import { peopleFor } from './people-store'
import { roomPeopleFor } from './room-people-store'

/** Who was picked on the new-group page, once Create made the group. */
export interface NewGroupPicks {
  people: readonly Person[]
  agents: readonly RoomAgent[]
  /** Can ask unless the owner chose Can work, by person. */
  roles: Readonly<Record<string, Role>>
  /** The role a new person gets by the link, or null for no link. */
  link: Role | null
  /** The first message: sent once everyone picked by name is in, else it stays in the box. */
  message: string
}

/**
 * What is left to do after Create made a group: give each picked person the agents their row named, add them, make the
 * link for a new person. One step at a time, each remembered, so Try again repeats only what failed. Kept while the
 * app is open, and the link only here: it is a secret for one person.
 */
export class NewGroupModel extends Observable {
  people: Joining[] = []
  invite: CreatedInvite | null = null
  linkFailed: string | null = null
  /** The link's sheet is open. */
  showingLink = false
  /** The owner copied the link, or closed the card that says nobody has it. */
  linkDone = false
  busy = false
  private agents: readonly RoomAgent[] = []
  private link: Role | null = null

  constructor(private store: BotStore, readonly room: string) {
    super()
  }

  /** Runs every step for the picks. The group is `room`: nobody is added to any other. */
  async start(picks: NewGroupPicks) {
    this.agents = picks.agents
    this.people = joiningOf(picks.people, picks.agents, picks.roles)
    this.link = picks.link
    // In the box from the start, so it is never lost; it leaves the box as it is sent.
    if (picks.message) this.store.composerDrafts.set(this.room, null, picks.message)
    await this.run(() => {
      if (!picks.message || this.people.some((j) => j.step !== 'in')) return
      // Edited or sent by hand meanwhile: that is the owner's now.
      if (this.store.composerDrafts.get(this.room) !== picks.message) return
      this.store.composerDrafts.set(this.room, null, '')
      this.store.send(picks.message, this.room)
    })
  }

  retry() {
    return this.run(() => {})
  }

  /**
   * Closing the card removes and cancels nothing: Edit group adds whoever isn't in. Not while a run is on: it would take
   * out who failed, and the first message would go without them.
   */
  dismiss() {
    if (this.busy) return
    this.people = this.people.filter((j) => j.failed === null)
    if (this.linkFailed !== null) this.link = null
    this.linkFailed = null
    this.changed()
  }

  closeLink() {
    this.showingLink = false
    this.changed()
  }

  finishLink() {
    this.linkDone = true
    this.changed()
  }

  private async run(everyoneIn: () => void) {
    if (this.busy) return
    this.busy = true
    this.changed()
    for (const j of this.people) if (j.step !== 'in') await this.join(j)
    everyoneIn()
    if (this.link && !this.invite) await this.makeLink(this.link)
    this.busy = false
    this.changed()
    await Promise.all([roomPeopleFor(this.store, this.room).load(), peopleFor(this.store).load()])
  }

  private async join(j: Joining) {
    try {
      const client = await this.store.ready()
      if (j.step === 'give') {
        // What they hold now: a save replaces the whole list, so an old copy could take an agent back.
        const now = (await client.listPeople()).people.find((p) => p.personId === j.personId)
        if (!now) throw new HostError(404, 'They are not on this computer any more.')
        const roles = rolesToGive(now, j)
        if (roles) await client.setPersonAccess(j.personId, roles)
        j.step = 'add'
      }
      await client.addRoomPerson(this.room, j.personId)
      j.step = 'in'
      j.failed = null
    } catch (e) {
      j.failed = this.reason(e)
    }
    this.changed()
  }

  private async makeLink(role: Role) {
    try {
      const agents = Object.fromEntries(this.agents.map((a) => [a.id, role]))
      this.invite = await (await this.store.ready()).createInvite({}, agents, [this.room])
      this.linkFailed = null
      this.showingLink = true
    } catch (e) {
      this.linkFailed = this.reason(e)
    }
  }

  /** Kith's own words for a refusal; a computer that said nothing is named. */
  private reason(e: unknown): string {
    if (e instanceof HostError && !e.isTransient) return e.message
    return `${this.store.hostName} didn't answer.`
  }
}

const models = new WeakMap<BotStore, Map<string, NewGroupModel>>()

/** The steps of a group made in this window, or null: an older group has none. */
export const newGroupOf = (store: BotStore, room: string): NewGroupModel | null => models.get(store)?.get(room) ?? null

export function startNewGroup(store: BotStore, room: string, picks: NewGroupPicks): NewGroupModel {
  let byRoom = models.get(store)
  if (!byRoom) models.set(store, (byRoom = new Map()))
  const model = new NewGroupModel(store, room)
  byRoom.set(room, model)
  void model.start(picks)
  return model
}
