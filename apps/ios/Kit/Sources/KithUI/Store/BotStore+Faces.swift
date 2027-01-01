import KithKit
import Foundation

/// The faces of the people in this computer's groups.
extension BotStore {
    /// This computer's photos, per signed-in account.
    var photos: PersonPhotos {
        if let facePhotos { return facePhotos }
        let made = PersonPhotos(cache: PersonPhotoCache(context: storage, computer: computer.id)) { [weak self] ref in
            guard let client = self?.client else { throw CancellationError() }
            let photo = try await client.roomPhoto(room: ref.room, key: ref.key)
            return (photo.type, photo.data)
        }
        facePhotos = made
        return made
    }

    /// Whether other people are in the group: its own messages then carry their time, and a pause starts a new run.
    func hasPeople(_ room: String) -> Bool {
        myRooms[room] != nil || (roomStays[room] ?? []).contains { $0.leftGen == nil }
    }

    /// A person in a group room. `id` is what the line says: `owner`, a key (an invited person's app) or a person id (the
    /// owner's). `sky` is the one sent with their message.
    func face(_ id: String, name: String, in room: String, sky: Int? = nil) -> RoomFace {
        if let mine = myRooms[room] { return RoomFaces.member(mine, id: id, name: name, sent: sky) }
        return RoomFaces.owner(id: id, name: name, people: roomPeopleList, stays: roomStays[room] ?? [], ownerPhoto: ownerPhoto,
                               ownerSky: ownerSky, sent: sky)
    }

    /// The group's people without yourself: the ones its picture and header show.
    func groupFaces(_ room: String) -> [RoomFace] {
        if let mine = myRooms[room] { return RoomFaces.memberGroup(mine) }
        guard isOwner else { return [] }
        return (roomStays[room] ?? []).filter { $0.leftGen == nil }.compactMap { stay in
            guard roomPeopleList.contains(where: { $0.personId == stay.person }) || knownPersonName(stay.person) != nil else { return nil }
            return face(stay.person, name: personName(stay.person), in: room)
        }
    }

    /// Yourself as the members page shows you: the owner, or an invited person's own row.
    func ownFace(in room: String, name: String) -> RoomFace {
        guard let mine = myRooms[room] else { return face(PersonSky.ownerSeed, name: name, in: room) }
        let you = mine.members?.first { $0.you }
        return RoomFaces.member(mine, id: you.flatMap { $0.owner ? PersonSky.ownerSeed : $0.key ?? $0.name } ?? name, name: name)
    }

    func picture(_ face: RoomFace, in room: String) -> PersonPicture? {
        face.hash.map { PersonPicture(ref: PersonPhotoRef(hash: $0, room: room, key: face.key), photos: photos) }
    }

    /// On every hello, so after a `resync` too: the people list once, then who is in each group, for the list's
    /// pictures. A failed photo may be asked again. Arriving photos send a `resync`, so this has to stay one `people` call.
    func rereadFaces() async {
        facePhotos?.retry()
        guard isOwner else { return }
        await readPeopleNames()
        for room in bots.values.filter(\.isGroup).map(\.id) { await readStays(room) }
        scheduleSave()
    }

    /// The link dropped or the stream starts over: what is held is old until it is read again.
    func forgetLiveLists() {
        // Demos seed their own answers and have no link.
        guard !DemoScreens.active else { return }
        (liveRooms, livePeople, liveStays) = (false, false, [])
    }

    /// Whether this group shows the reader's own photo (`PhotoNotice`).
    func photoHere(_ room: String) -> PhotoNotice.Here {
        guard myRooms[room] != nil || bots[room]?.isGroup == true else { return .no }
        if let mine = myRooms[room] { return PhotoNotice.member(mine, live: liveRooms) }
        // An invited person's group without its room, or an owner not yet heard from.
        guard isOwner else { return .unknown }
        return PhotoNotice.owner(photo: ownerPhoto, enabled: roomPeopleEnabled[room] == true, stays: roomStays[room] ?? [],
                                 live: livePeople && liveStays.contains(room))
    }

    /// The owner's people as the computer lists them now; a photo no row names any more leaves the phone.
    func setPeople(_ list: ListedHostPeople) {
        livePeople = true
        roomPeopleList = list.people
        ownerPhoto = list.ownerPhoto
        ownerSky = list.ownerSky
        photos.keep(only: RoomFaces.hashes(people: list.people, ownerPhoto: list.ownerPhoto))
        scheduleSave()
    }
}

extension BotStore {
    /// How an invited person's app draws one of her room's agents: what the computer says it looks like, else her own bot's
    /// look, else the picture picked from its name.
    func agentLook(_ agent: String, in room: String) -> (source: String?, color: String) {
        if let avatar = myRooms[room]?.agentList?.first(where: { $0.id == agent })?.avatar { return (avatar.source, avatar.color) }
        return (bots[agent]?.avatarSource, bots[agent]?.avatarColor ?? "")
    }
}
