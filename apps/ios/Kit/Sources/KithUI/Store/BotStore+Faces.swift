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

    /// A person in a group room. `id` is what the line says: `owner`, a key (an invited person's app) or a person id (the owner's).
    func face(_ id: String, name: String, in room: String) -> RoomFace {
        if let mine = myRooms[room] { return RoomFaces.member(mine, id: id, name: name) }
        return RoomFaces.owner(id: id, name: name, people: roomPeopleList, stays: roomStays[room] ?? [], ownerPhoto: ownerPhoto)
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

    /// On every hello, so after a `resync` too: who is in each group is read, for the list's pictures, and a failed photo
    /// may be asked again.
    func rereadFaces() async {
        facePhotos?.retry()
        guard isOwner else { return }
        for room in bots.values.filter(\.isGroup).map(\.id) { await refreshRoomPeople(room) }
    }

    /// The owner's people as the computer lists them now; a photo no row names any more leaves the phone.
    func setPeople(_ list: ListedHostPeople) {
        roomPeopleList = list.people
        ownerPhoto = list.ownerPhoto
        photos.keep(only: RoomFaces.hashes(people: list.people, ownerPhoto: list.ownerPhoto))
        scheduleSave()
    }
}

extension AccountStore {
    /// What seeds the face of someone in a one-to-one chat: their key when a computer of yours lists them, else their
    /// account id, else (no contact yet) the chat's own id.
    public func drawnSeed(userId: String?, else id: String) -> String {
        guard let userId else { return id }
        return stores.values.lazy.compactMap { store in store.roomPeopleList.first { $0.userId == userId }?.key }.first ?? userId
    }
}
