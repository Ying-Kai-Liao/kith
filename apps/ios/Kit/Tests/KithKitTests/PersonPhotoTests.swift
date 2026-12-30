import CryptoKit
import Foundation
import ImageIO
import Testing
import UIKit
import UniformTypeIdentifiers
@testable import KithKit

/// The Mac and web app draw the same sky from these, so the values are shared.
@Test func theSkyIsPickedByTheKey() {
    for (seed, hash, index) in [("owner", UInt32(4_117_187_796), 4), ("p_0000000000000001", 1_521_589_411, 3),
                                ("p_0123456789abcdef", 1_045_839_060, 4), ("user_ines", 2_474_359_704, 0), ("林", 1_589_864_022, 6)] {
        #expect(PersonSky.hash(seed) == hash)
        #expect(PersonSky.index(seed) == index)
    }
}

/// Outside a group the seed is the account id; the computer names the same skies.
@Test func theSkyOfAnAccountIsTheSameEverywhere() {
    for (id, sky) in [("user_owner", 2), ("user_ines", 0), ("user_sam", 6), ("user_ann", 6), ("user_callum", 1)] {
        #expect(PersonSky.index(id) == sky)
    }
    #expect(PersonSky.index("user_sam", sky: 3) == 3)
    for outside in [-1, 8] { #expect(PersonSky.index("user_sam", sky: outside) == 6) }
}

@Test func theNamedSkyComesFirstAndTheSentOneOutlivesTheMember() {
    var listed = room
    listed.members?[1].sky = 5
    listed.members?[0].sky = 2
    #expect(RoomFaces.member(listed, id: "p_1", name: "Ines", sent: 7).sky == 5)
    #expect(RoomFaces.member(listed, id: "owner", name: "Rowan").sky == 2)
    #expect(RoomFaces.member(listed, id: "p_9", name: "Old", sent: 7).sky == 7)
    let people = [HostPerson(personId: "ines", name: "Ines", sky: 4)]
    #expect(RoomFaces.owner(id: "ines", name: "Ines", people: people, stays: [], ownerPhoto: nil, sent: 1).sky == 4)
    #expect(RoomFaces.owner(id: "gone", name: "Old", people: people, stays: [], ownerPhoto: nil, sent: 1).sky == 1)
    #expect(RoomFaces.owner(id: "owner", name: "Rowan", people: people, stays: [], ownerPhoto: nil, ownerSky: 3).sky == 3)
}

@Test func theLetterIsOfARealNameOnly() {
    #expect(PersonSky.letter("ines") == "I")
    #expect(PersonSky.letter("林美") == "林")
    for name in ["", "  ", "A guest", "No name yet", "The owner", "the owner", "this person", "Deleted account"] {
        #expect(PersonSky.letter(name) == nil)
    }
}

@Test func aPauseStartsAPersonsRunAgain() {
    let start = Date(timeIntervalSince1970: 1_000)
    #expect(!ChatRuns.lapsed(author: "person:p_1", previous: start, at: start + 300, people: false))
    #expect(ChatRuns.lapsed(author: "person:p_1", previous: start, at: start + 301, people: false))
    #expect(ChatRuns.lapsed(author: "user", previous: start, at: start + 301, people: true))
    // A 1:1 and the agents keep their runs.
    #expect(!ChatRuns.lapsed(author: "user", previous: start, at: start + 301, people: false))
    #expect(ChatRuns.lapsed(author: "agent:ada", previous: start, at: start + 301, people: true))
    #expect(!ChatRuns.lapsed(author: "agent:ada", previous: start, at: start + 301, people: false))
}

private let ownerHash = String(repeating: "a", count: 64), inesHash = String(repeating: "b", count: 64)

private let room = HostContract.MyRoom(
    id: "r", name: "Spring menu", agents: [], ownerName: "Rowan Pike", stay: 1,
    members: [HostContract.MyRoomMember(name: "Rowan Pike", owner: true, you: false, photo: ownerHash),
              HostContract.MyRoomMember(name: "Ines", owner: false, you: true, key: "p_1", photo: inesHash),
              HostContract.MyRoomMember(name: "Callum", owner: false, you: false, key: "p_2")])

@Test func anInvitedPersonsFacesComeFromTheMemberList() {
    let owner = RoomFaces.member(room, id: "owner", name: "Rowan Pike")
    #expect(owner.hash == ownerHash && owner.key == nil && owner.seed == "owner" && owner.role == "Owner")
    let ines = RoomFaces.member(room, id: "p_1", name: "Ines")
    #expect(ines.hash == inesHash && ines.key == "p_1" && ines.role == "Invited by Rowan")
    // Someone who left: the drawn face from their key, and no role.
    let gone = RoomFaces.member(room, id: "p_9", name: "Old")
    #expect(gone.hash == nil && gone.seed == "p_9" && gone.role == nil)
    #expect(RoomFaces.memberGroup(room).map(\.id) == ["owner", "p_2"])
    #expect(RoomFaces.hashes(rooms: [room]) == [ownerHash, inesHash])
}

@Test func theOwnersFacesComeFromThePeopleList() {
    let people = [HostPerson(personId: "ines", name: "Ines", key: "p_1", photo: inesHash),
                  HostPerson(personId: "cal", name: "Callum", revoked: true, userId: "user_cal", photo: ownerHash)]
    let stays = [HostContract.RoomPerson(person: "ines", joinedGen: 1), HostContract.RoomPerson(person: "cal", joinedGen: 2)]
    func face(_ id: String, _ stays: [RoomStay]) -> RoomFace { RoomFaces.owner(id: id, name: "n", people: people, stays: stays, ownerPhoto: ownerHash) }
    let ines = face("ines", stays)
    #expect(ines.hash == inesHash && ines.key == "p_1" && ines.seed == "p_1" && ines.role == "Invited by you")
    #expect(face("owner", stays).hash == ownerHash)
    // Paused, or not in this room: no photo.
    #expect(face("cal", stays).hash == nil && face("cal", stays).seed == "user_cal")
    #expect(face("ines", [HostContract.RoomPerson(person: "ines", joinedGen: 1, leftGen: 2)]).hash == nil)
    #expect(RoomFaces.hashes(people: people, ownerPhoto: nil) == [inesHash])
}

@Test func anOlderHostNamesNoPhotos() throws {
    let list = try JSONDecoder().decode(ListedHostPeople.self, from: Data(#"{"people":[{"personId":"ines","name":"Ines"}]}"#.utf8))
    #expect(list.ownerPhoto == nil && list.people[0].photo == nil && list.people[0].key == nil)
    #expect(list.people[0].seed == "ines")
    let face = RoomFaces.owner(id: "ines", name: "Ines", people: list.people, stays: [HostContract.RoomPerson(person: "ines", joinedGen: 1)], ownerPhoto: nil)
    #expect(face.hash == nil)
}

private func picture(width: Int = 4, height: Int = 2, orientation: Int = 1) -> Data {
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    let image = UIGraphicsImageRenderer(size: CGSize(width: width, height: height), format: format).image { context in
        UIColor.systemTeal.setFill()
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    }
    let data = NSMutableData()
    let destination = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(destination, image.cgImage!, [kCGImagePropertyOrientation: orientation] as CFDictionary)
    CGImageDestinationFinalize(destination)
    return data as Data
}

private func hex(_ data: Data) -> String { SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined() }

private func wire(_ data: Data) -> String {
    data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
}

private actor Count {
    var value = 0
    func add() { value += 1 }
}

private func folder() -> URL { FileManager.default.temporaryDirectory.appending(path: "photos-\(UUID().uuidString)") }

@Test func onlyASmallPictureOfTheAskedHashIsTaken() {
    let jpeg = picture()
    #expect(PersonPhotoCache.checked(type: "image/jpeg", data: wire(jpeg), hash: hex(jpeg)) == jpeg)
    #expect(PersonPhotoCache.checked(type: "image/png", data: wire(jpeg), hash: hex(jpeg)) == nil)
    #expect(PersonPhotoCache.checked(type: "image/jpeg", data: wire(jpeg), hash: inesHash) == nil)
    let text = Data("<html>".utf8)
    #expect(PersonPhotoCache.checked(type: "text/html", data: wire(text), hash: hex(text)) == nil)
    let big = jpeg + Data(count: PersonPhotoCache.maxBytes)
    #expect(PersonPhotoCache.checked(type: "image/jpeg", data: wire(big), hash: hex(big)) == nil)
    #expect(!PersonPhotoCache.isHash("../" + String(repeating: "a", count: 61)))
}

@Test func oneRequestPerHashAndTheDiskKeepsIt() async {
    let jpeg = picture(), hash = hex(picture()), folder = folder(), asked = Count()
    let cache = PersonPhotoCache(folder: folder)
    let fetch: PersonPhotoCache.Fetch = {
        await asked.add()
        try await Task.sleep(for: .milliseconds(50))
        return ("image/jpeg", wire(jpeg))
    }
    async let a = cache.data(hash: hash, request: "a", fetch: fetch)
    async let b = cache.data(hash: hash, request: "b", fetch: fetch)
    let both = await [a, b]
    #expect(both == [jpeg, jpeg])
    #expect(await asked.value == 1)
    // A new launch, offline.
    let offline: PersonPhotoCache.Fetch = { throw CancellationError() }
    #expect(await PersonPhotoCache(folder: folder).data(hash: hash, request: "a", fetch: offline) == jpeg)

    // No member list names it any more: it goes.
    await cache.keep(only: [])
    #expect(await PersonPhotoCache(folder: folder).data(hash: hash, request: "a", fetch: offline) == nil)
}

@Test func aRefusalIsNotAskedAgainUntilANewConnection() async {
    let cache = PersonPhotoCache(folder: folder()), asked = Count()
    let refuse: PersonPhotoCache.Fetch = {
        await asked.add()
        throw CancellationError()
    }
    _ = await cache.data(hash: inesHash, request: "a", fetch: refuse)
    _ = await cache.data(hash: inesHash, request: "a", fetch: refuse)
    #expect(await asked.value == 1)
    await cache.retry()
    _ = await cache.data(hash: inesHash, request: "a", fetch: refuse)
    #expect(await asked.value == 2)
}

@Test func nothingIsKeptAfterAWipeOrClose() async {
    let jpeg = picture(), hash = hex(picture()), folder = folder()
    let fetch: PersonPhotoCache.Fetch = { ("image/jpeg", wire(jpeg)) }
    let cache = PersonPhotoCache(folder: folder)
    _ = await cache.data(hash: hash, request: "a", fetch: fetch)
    await cache.wipe()
    #expect(!FileManager.default.fileExists(atPath: folder.path(percentEncoded: false)))
    cache.close()
    #expect(await cache.data(hash: hash, request: "a", fetch: fetch) == nil)
    #expect(!FileManager.default.fileExists(atPath: folder.path(percentEncoded: false)))
}

@Test func aPhotoIsDecodedAtItsDrawnSizeAndTurnedAsItSays() throws {
    let wide = try #require(PersonPhotoCache.thumbnail(picture(width: 400, height: 200), pixels: 36))
    #expect(wide.cgImage?.width == 72 && wide.cgImage?.height == 36)
    // Orientation 6 is a quarter turn.
    let turned = try #require(PersonPhotoCache.thumbnail(picture(width: 400, height: 200, orientation: 6), pixels: 36))
    #expect(turned.cgImage?.width == 36 && turned.cgImage?.height == 72)
}
