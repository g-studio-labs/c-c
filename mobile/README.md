# mobile/ · cac-core for Kotlin and Swift

A thin UniFFI facade over [`core/`](../core): the same source gives the Kotlin
that [`android/`](../android) uses and the Swift an iOS app would. It decides
nothing. If a rule is missing, it goes in the core and every app gets it.

What it does own:

- **The runtime.** Parts of the core start tokio tasks from plain methods. Every
  call here enters a runtime of its own, so any thread will do.
- **Cancellation.** Cancelling a coroutine or a `Task` stops the waiting, not the
  work. A token renewal cut halfway would sign the person out everywhere.
- **Failures on your side.** A listener or a store that throws loses that one
  call. It does not take the app down.

## Building

Rust is compiled on the build box (see the root `CLAUDE.md`), from the root:

```sh
scripts/remote.sh -- mobile/scripts/box-setup.sh                      # once: targets and NDK
scripts/remote.sh --out mobile/generated -- mobile/scripts/build.sh   # everything
scripts/remote.sh --out mobile/generated -- mobile/scripts/build.sh bindings x86_64
(cd mobile && ../scripts/remote.sh -- bash -c 'source scripts/box-env.sh; cargo test --test facade')
```

`mobile/generated/` (ignored by git) ends up with `kotlin/`, `swift/` and
`jniLibs/<abi>/libcac_mobile.so`. `android/` reads it from there.

`mobile/scripts/fake_server.py` is a pretend backend with invented data, for
trying an app by hand. Its header says how.

Two things UniFFI 0.29 gets wrong with the core's types, and where they are
handled: an error with a `message` field (`ApiError` is `flat_error`; use
`CacError`), and `InboxTarget.Conversation`, fixed in the generated Kotlin by
`build.sh`. A new type that breaks the Kotlin only shows when `android/` compiles.

## From Swift

Built on a Mac by the iOS work (22-12-2026): the generated Swift compiles
in Swift 6 mode, after `scripts/patch_swift.py` (run by both build scripts)
fixes the async engine code: Swift's `Task` named with its module (the core's
`Task` hides it) and the closures it captures marked for Swift 6.

`generated/swift/` has two modules, because the core's types live in their own
crate: `cac_core.swift` (records and enums: `Session`, `MyWorkState`,
`WorkLens`…) and `cac_mobile.swift` (`CacCore`, `SecureStorage`,
`CoreListener`, the free functions). Each one has its `…FFI.h` and its
`…FFI.modulemap`.

1. On a Mac, build the static library for the device and the simulator:

   ```sh
   cd mobile
   rustup target add aarch64-apple-ios aarch64-apple-ios-sim
   cargo build --release --lib --target aarch64-apple-ios
   cargo build --release --lib --target aarch64-apple-ios-sim
   ```

2. Put both headers in one folder with a single `module.modulemap` that joins
   the two generated ones, and make the xcframework:

   ```sh
   mkdir -p generated/headers
   cp generated/swift/*.h generated/headers/
   cat generated/swift/*.modulemap > generated/headers/module.modulemap
   xcodebuild -create-xcframework \
     -library target/aarch64-apple-ios/release/libcac_mobile.a -headers generated/headers \
     -library target/aarch64-apple-ios-sim/release/libcac_mobile.a -headers generated/headers \
     -output generated/CacMobile.xcframework
   ```

3. Add the xcframework to the app target **and both `.swift` files to that same
   target**. They refer to each other's types without an `import`, so they
   cannot be split into two Swift modules.

### Storage in the Keychain

`SecureStorage` is yours to implement: `kSecClassGenericPassword`, the key as
`kSecAttrAccount`, and `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`. The
`ThisDeviceOnly` part matters: a session restored on another phone brings a
refresh token already spent, which the server takes for theft. `set` must not
return before the value is stored. Never log a value.

```swift
final class KeychainStorage: SecureStorage, @unchecked Sendable {
    func get(key: String) throws -> String? { /* SecItemCopyMatching; nil on errSecItemNotFound */ }
    func set(key: String, value: String) throws { /* SecItemUpdate, or SecItemAdd if it was not there */ }
    func remove(key: String) throws { /* SecItemDelete */ }
}
```

Throw `HostError.Failed(reason:)` with the `OSStatus`, not with the value.

If `get` throws while starting, `CacCore(...)` throws `CacError.Storage`
instead of starting signed out (a Keychain read before the first unlock, say).
Nothing is deleted: say it and construct again when the person retries.

Some failures never pass, and retrying would be a dead end: offer «Sign in
again» (`common:misc.signInAgain`) too. It calls
`forgetStoredSession(storage:)`, which removes the stored session, and then
constructs again. Never call it on your own.

### Notices on the main thread

`CoreListener` is called from the core's threads, and two notices can overtake
each other. So use a notice as «read again» and take everything from
`workspace()`, on the main actor:

```swift
@MainActor @Observable final class CoreStore {
    private(set) var workspace: Workspace?
    /// The last visit whose workspace finished loading, well or badly.
    private(set) var opened: UInt64?
    @ObservationIgnored private var core: CacCore!

    func start() async throws {
        // `Task` is also a type of the core: Swift's one is `_Concurrency.Task`.
        let listener = Listener { [weak self] in _Concurrency.Task { @MainActor in self?.read() } }
        core = try await _Concurrency.Task.detached {
            try CacCore(
                config: MobileConfig(baseUrl: "https://cac.guz-studio.dev", allowPlainHttp: false),
                storage: KeychainStorage(), listener: listener)
        }.value
        read()
    }

    /// On `.task(id: visit)` of the signed-in screen, on coming back to the
    /// foreground, and on «Retry».
    func open(visit: UInt64) async {
        await core.openWorkspace()
        // The load of whoever left can end after this one.
        opened = max(opened ?? 0, visit)
    }

    private func read() {
        guard core != nil else { return }
        workspace = core.workspace()
    }
}

final class Listener: CoreListener {
    private let changed: @Sendable () -> Void
    init(_ changed: @escaping @Sendable () -> Void) { self.changed = changed }
    func sessionChanged(session: Session?) { changed() }
    func orgsChanged(state: OrgsState) { changed() }
    func treeChanged(state: TreeState) { changed() }
    func myWorkChanged(state: MyWorkState) { changed() }
    func connectionChanged(state: ConnectionState) { changed() }
    func changed(what: Changed) { changed() }
    func serverEvent(event: ServerEvent) {}
}
```

### Two people on one phone

Ana signs out and Bob signs in. The first Android version showed him Ana's
tasks and organizations. These are the ways to get there, and out:

- **A late answer.** Ana pulls to refresh on a slow network and signs out; the
  answer arrives with Bob in. The core drops it (`core/src/person.rs`), so nothing
  of it shows, as long as you **do not keep a copy of the state**: replace what you
  paint with each `workspace()`, never merge into what was there.
- **Two reads.** `session()` and then `myWork()` can be of two people if someone
  leaves in between. `workspace()` reads both from the same one.
- **What the screen remembers.** Rows already computed, a scroll, an open sheet,
  a form. Hang the signed-in screen from the visit, `.id(workspace.visit)`, and
  all of it goes away together. The visit changes even when the same person
  comes back; `session.id` does not.
- **The sign-in form.** It outlives whoever used it. Empty the user and the
  password as soon as `session()` is not `nil`, also when `login` throws: with a
  `Storage` error the person is in, and the password would still be there when
  they leave.
- **A failed load is not an empty one.** With `orgs.orgs` empty, look at
  `orgs.error` first (say so, with «Retry»), then at `orgs.loading` or
  `opened != visit` (still loading), and only then say there are none.

In Android this is one function, `stageOf` in `data/Stage.kt`, and screens only
ever get its result. Do the same: a rule that every screen has to remember is
one that the next screen forgets.

### The open task

`mobile/src/task.rs`. One task is open at a time.

- `openTask(written:)` takes an id or a ref (`proteus-12`) and answers the id;
  `closeTask()` when no screen shows one. `taskView(locale:)` is what to paint,
  read again on `changed(.task)`: a sheet whose `visit` or `taskId` is not the
  one of the screen is not painted. `taskId == nil` after it was open: someone
  deleted it.
- `taskMentions` and `mentionIn` (positions in
  UTF-16 units, as a text field counts them) and `commentReachesNoOne`.
- The field holds the markdown and shows names: `composerChips(text:)` says what
  to show as a chip and `composerChange(before:after:cursor:)` erases a chip
  whole (`mobile/src/composer.rs`, also for messages).
- The comment being written lives in the core: `keepCommentDraft(owner:taskId:
  text:internal:)` on every keystroke and every flip of the switch,
  `commentDraft(taskId:)` to paint the box (read it again on `changed(.task)`),
  `sendCommentDraft(taskId:)` to send it. It carries whether the client reads
  it, it is forgotten by the core once published even if the screen was left,
  and only whoever wrote it gets it back. Do not keep the text or the switch in
  the screen's saved state.
  While `uploading` names a file there is no sending, and while `sending` there
  is no attaching. `failed` means it did not arrive: say so with a retry, and
  `unsentComments()` lists those tasks to say it from any other screen.
- `saveTaskTitle(base:title:)` and `saveTaskDescription(base:description:)`,
  where `base` is what the text said when the editor opened. A string back means
  someone saved that meanwhile and nothing was written: show it, keep what the
  person wrote, and save over it only if they say so, by passing it as `base`.
- Agenda: `myWorkAgenda(filter:locale:today:)` groups by due date (`today` is
  the phone's day); `workByDate()` / `setWorkByDate(byDate:)` remember the choice.
- Filters of My work: `workMembers()`, `myWorkFilterOptions(members:filter:)`
  and `unassignedFilter()`; the chosen values go back in `TaskFilter`.
- A new task: `taskDestinations()`, `peopleToAssign()`, `createTask(draft:)`,
  which answers the id and refuses a second one while the first is on its way.
- `openTask(written:)` answers `nil` only when the server says there is no such
  task; it **throws** when a ref could not be asked about (offline, 5xx): show
  that with a retry, not «not found».
- `safeFileName(name:)` before writing a downloaded file: its uploader named it.
- Files: `taskFile(attachmentId:)` downloads with the session, `linkedTaskFile`
  says whether a link in a text is one of them, `attachToComment` uploads and
  cites it in the draft, `maxAttachmentBytes()`.
- Links: `linkTarget(href:)` for the screen to open, `webAddress(href:)` for what
  the phone has no screen for.
- Texts with format are drawn from `markdown(text:)`, already split into blocks
  (`mobile/src/markdown.rs`).

### Documentation (`src/docs.rs`)

- `docTreeRows(query:locale:)` is the tree of spaces, their documents and the
  pages known of each; `docAttention(query:locale:)`, what is stale or has no
  owner.
- `docView(locale:)` is everything a document screen paints, read at once. Drop
  one whose `visit` is not the one on screen. `target == nil` means none open.
- The text comes in `pieces`, each one markdown: put them in a lazy list, so
  that a long document is not laid out at once. `jumpPiece` asks to scroll to
  one; answer with `docJumpDone()`.
- Follow links with `followDocLink(href:)`. Ask `docLinkOf(href:)` first: a
  `web` one is the platform's to open.
- Pictures of this server need the session: `docImage(path:)` gives the bytes.
- Nobody announces that a document changed: call `refreshDoc()` when the app
  comes back to the front.

Writing (`src/doc_edit.rs`): `startDocEdit()` or `newDocPage(parentId:)` when
`editable` or `canAddPages`, and `docView().edit` is the draft. Fill the fields
when `session` changes and send every keystroke with it (`draftDocBody`,
`draftDocTitle`). `saveDoc()`; if someone saved first, `conflict` and `theirs`
are there and nothing is overwritten until `askDocOverwrite()` or
`askDocLoadTheirs()` is answered. Whatever would lose text leaves a `question`
instead: show it and call `answerDocQuestion(yes:)`.

### Personal notes (`src/notes.rs`)

`openNotes()` on entering and read `notesView(locale:)` again on
`changed(.notes)`; drop one of another `visit`. `openNote`, `createNote`,
`openNoteTrash`, `restoreNote`, `askPurgeNote`, `askEmptyNoteTrash`,
`toggleNoteFavorite`, `askDeleteNote`, `searchNotes`. Writing is `startNoteEdit()`,
`draftNoteTitle/Body(session:)` and `saveNote(locale:)`. Whatever would lose text
or delete leaves a `question`: answer it with `answerNoteQuestion(yes:)`. If
another device saved first, `conflict` says which page kept the text.

### What is kept on disk

Comments, messages, the document and the note being written are saved through
`Storage` under `drafts-<user id>`, grouped a second after the last keystroke,
and read back on the next start. There is nothing to call: keep calling
`stream().stop()` when the app goes to the background, which writes what is
pending. Signing out by hand removes them; an expired session does not. Each
text is kept up to 256 KiB and 1 MiB in all. Attachments are only their citation
in the text: a file still uploading when the app dies is lost.

`NoteEdit.unconfirmed` and `DocEdit.unconfirmed` are now lists (they were one
optional string): every text of a save that got no answer. The apps do not need
to read them.
`DocEditError` gained `inDoubt`: the save may have arrived.

### What the app has to do

- `openWorkspace()` after signing in, on starting with `gate() == .open`, and on
  coming back to the foreground: it opens the stream and reloads what changed
  meanwhile. `stopStream()` on going to the background.
- `sessionChanged` also fires when a token is renewed. Compare the person's `id`
  before reloading anything.
- What counts as finished is `WorkRow.finished`, its name `statusLabel`, and
  whether to say there is no connection `connectionNeedsNotice`.
- Paint due dates from `WorkRow.due`, never from `dueAt`: it is a date kept as an
  instant, and the phone's calendar moves it a day west of Greenwich.
- Texts come from `text(locale:key:)`, the catalog every app shares
  (`app/src/locales`), and failures from `errorPhrase`.
- `../android` does all of this in `data/CoreRepository.kt` and `data/Stage.kt`.

## Calls (`src/calls.rs`)

The core's voice room (`core/src/voice.rs`) with an engine of the platform's.
Implement `CallEngine` with LiveKit's SDK for your platform (`join`, `leave`,
`setMic`, `setDeaf`, `setCamera`), give it to `setCallEngine` once, and report
what happens in the room:

- `join` connects with the microphone **closed**; the core opens it with
  `setMic` when it returns, unless the person muted meanwhile. `setMic(false)`
  silences at once, without waiting for the network.
- `callEngineEvent`: who joined or left, who speaks, who is muted, whose video
  is on, a disconnection. `join` returns your identity and reports
  `MicUnavailable` if it got in without a microphone.
- `callRoomMetadata`: the room's metadata as it is, on joining and on every
  change. It is what lights the recording warning.

Call `pauseCallCamera()` when the app goes out of sight (another app, a locked
phone): the camera turns off, `state.cameraPaused` is there to be said in the
call (`common:voice.cameraPaused`), and only the person turns it on again.
`acceptCallRing` and `declineCallRing` take the ring that was on screen.

Paint `call(locale)` again on each `Changed.Call`. `callRooms()` and
`openMeetings()` say where one can talk; `watchCallRooms(true)` while that list
is on screen. Signing out leaves the call: the core calls `leave` itself.

The frames of a video never cross the facade: ask your SDK for the track of the
identity the layout names.

On iOS nothing of this is written or tried.

## Channels and conversations

`src/comms.rs`. Two things to paint, each read at once and stamped with its
`visit`: paint one only if it is the visit of `workspace()`, and read it again on
`Changed::Comms`, `Changed::Thread` and `Changed::Counters`, and after your own
calls return.

| To paint | Call |
|---|---|
| The list of channels and directs | `commsView(query:locale:)`; `reloadComms()` to pull |
| The number on the tab | `commsBadge()` |
| The conversation in front | `threadView(locale:)` |
| Which named agents answer in a channel, and whose | `seatedAgents(spaceId:)` |

**Showing one.** `frontConversation(c)` puts it in front and
`followConversation()` reads it; leaving, `leaveConversation()` and
`followConversation()` again. Only what is in front is kept up to date and marked
as read. `frontConversation` is `false` while the channels have not arrived: ask
again on the next notice. Tell `threadAtTail` whether the newest message is in
view, and call `loadOlder()` near the oldest.

**Writing.** The text being written lives in the core, per conversation and per
person: `writeDraft` on every change, `draft(c)` to fill the field. It survives
leaving the screen, an expired session and the system closing the app (see
«What is kept on disk»), and nobody else gets it. `sendDraft` empties it only if the message went, and asking
again does not publish it twice (`draft.unsent` says the last try is in doubt).
`startEdit` puts the draft aside and `cancelEdit` or saving brings it back.
`attachToDraft` uploads and cites the file in the text.

Mentions and attached files are markdown in the draft: `composerChips` says which
ranges to show as a name, and `composerChange(before:after:cursor:)` makes
erasing part of one erase all of it. Positions are UTF-16 units
(`String.utf16` in Swift). `mentionOptions` and `insertMention` offer and put
them.

**Links** of a message: `messageLink(href)` says what it is. A `.place` goes
through `followMessageLink`, which names the channel or direct it led to. A
picture is `messagePicture(path)`, any other file `saveMessageFile(path, target)`.
Delete what you save when the person leaves.

## «Por atender» (what agents are waiting for)

`mobile/src/requests.rs`. The lists, filters and answers are the core's.

| Call | What it does |
|---|---|
| `requestsView(locale)` | `state` (the core's `RequestsState`), one `RequestLine` per request by code (kind, task, times in milliseconds, how a closed one ended) and the «more in another organization» phrases. Read it again on every change |
| `showRequests()` / `leaveRequests()` | The screen is in front, or no longer |
| `loadRequests()`, `loadMoreRequests()` | First page, next page |
| `setRequestScope(scope)`, `setRequestsResolvedOpen(open)` | Mine or the team's; unfold the closed ones, which are only asked for then |
| `answerRequest(code, version, answer)` | `AnswerDraft` per kind. `version` is the one the person read: if the request is another one now it fails with `request-changed` and sends nothing. Also fails without sending if what the kind asks for is missing |
| `requestTyped(code)` / `keepRequestTyped(owner, code, typed)` | What is half written for a request. The core keeps it (and saves it to disk) and forgets it once answered |
| `attachRequestScreenshot(taskId, fileName, bytes)` | For a test: its `url` goes in the answer |

- `state.mineCount` is known from the start, without opening the screen.
- What is half typed in an answer is the app's to keep, **with who typed it**.

## Points to answer (`doc_points.rs`)

`docPoints(locale)` reads the points of the page that is open (`null` on a cover);
`replyDocPoint(pointId, body, locale)` (empty id: the whole page) and
`markDocPoint(pointId, Applied/Discarded/Reopened, locale)` return why it could not
be done, or `null`. Nothing is kept here: read again after writing. Every text is
plain, never Markdown: an outsider may have written it. Attachments and live
waiting are not offered yet.

## Account (`account.rs`)

`checkNewPassword(current, next, confirm)` says whether the form can be sent;
`changePassword` also clears «must change it», so the gate opens by itself.
`updateProfile(name, email)` and `setLanguage("es" | "en" | "")` leave the new
values in the session. `notificationPrefs(locale)` is empty if they could not be
read; `toggleNotification(key, locale)` answers the rows as the server left them.

## Organization (`org.rs`)

`org_view(query, locale)` reads the current organization in one go: members
(filtered by user or email), what it sent (only for who administers) and the
invitations to oneself. `problem` set means a list could not be read: keep the
previous one on screen. `add_org_member` answers `Invited` when the server asks
for consent. `create_org_account` and `resend_org_account_link` return an
`AccountNotice`; `ShowLink` means the mail did not leave.

Without `loaded` there is nothing to offer: show the problem and a retry. A role
is chosen and then confirmed with `role_change_label`; a failed change or
removal is worded by `member_change_phrase`.

Both screens also list, read-only, what is managed from the desktop:
`personal_tokens(locale)` (never a token value) and `OrgView.integrations`
(never an ingest key).
