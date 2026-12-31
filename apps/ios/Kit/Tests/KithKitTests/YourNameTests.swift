import Testing
@testable import KithKit

struct YourNameTests {
    @Test func signedOutHasNoNameRow() {
        #expect(YourName(signedIn: false, own: "Ines Duarte") == nil)
    }

    @Test func nameRowSaysTheNameOrHowYouAreShown() {
        #expect(YourName(signedIn: true, own: " Ines Duarte ")?.subtitle == "Ines Duarte")
        for none in [nil, "", "   ", "ines@example.com"] as [String?] {
            let row = YourName(signedIn: true, own: none)
            #expect(row != nil && row?.name == nil)
            #expect(row?.subtitle == "Shown as \u{201C}A guest\u{201D}")
        }
    }

    @Test func saveNeedsAChangedName() {
        var edit = YourNameEdit(current: "Ines Duarte")
        #expect(edit.draft == "Ines Duarte" && !edit.canSave)
        for draft in ["", "   ", "Ines Duarte ", "ines@example.com"] {
            edit.draft = draft
            #expect(!edit.canSave, "\(draft)")
            #expect(edit.start() == nil)
        }
        edit.draft = "  In\u{EA}s Duarte "
        #expect(edit.canSave)
        #expect(edit.start() == "In\u{EA}s Duarte")
    }

    @Test func aSecondTapOnSaveSendsNothing() {
        var edit = YourNameEdit(current: nil)
        edit.draft = "Ada"
        #expect(edit.start() == "Ada")
        #expect(!edit.canSave && edit.start() == nil)
    }

    @Test func aFailedSaveKeepsTheTypedNameAndCanBeTriedAgain() {
        var edit = YourNameEdit(current: nil)
        edit.draft = "Ada"
        _ = edit.start()
        edit.finish(saved: false)
        #expect(edit.failed && !edit.saving && edit.draft == "Ada" && edit.canSave)
        #expect(edit.start() == "Ada")
        #expect(!edit.failed)
    }

    @Test func aNameSetElsewhereReplacesOnlyAnUntouchedField() {
        var untouched = YourNameEdit(current: "Ines")
        untouched.read("Ines Duarte")
        #expect(untouched.draft == "Ines Duarte" && !untouched.canSave)

        var typed = YourNameEdit(current: "Ines")
        typed.draft = "Nes"
        typed.read("Ines Duarte")
        #expect(typed.draft == "Nes" && typed.canSave)
    }
}
