import Foundation
import Observation

enum Editor: Identifiable {
    case space(Bool), device(Machine), bot(Bot?), session(Session), create(String), invite(Bool), check(Session), history, receipts
    var id: String {
        switch self {
        case .space(let new): "space-\(new)"
        case .device(let node): node.id
        case .bot(let bot): bot?.id ?? "bot"
        case .session(let session): session.id
        case .create(let bot): "create-" + bot
        case .invite(let node): "invite-\(node)"
        case .check(let session): "check-" + session.id
        case .history: "history"
        case .receipts: "receipts"
        }
    }
}

enum Page: Int { case inbox, pending, bots, settings }

@MainActor @Observable
final class Store {
    private let credentials: any CredentialStorage

    init(credentials: any CredentialStorage = Keychain()) {
        self.credentials = credentials
    }

    private var profile: Profile?
    private var scope: Fields = [:]
    private var ticket = 0
    private var generation = 0
    private var target = ""
    private var active = false
    private var sending = ""
    private var checked = ""
    private var removing: String?
    private var created: (session: String, space: String, generation: Int)?
    private(set) var board: Snapshot?
    private(set) var pending: [Pending] = []
    private(set) var waiting = ""
    private(set) var busy = false
    private(set) var online = false
    var relayChanged: Bool { profile?.relaySuspended == true }
    private(set) var ready = false
    var path: [String] = []
    var page = Page.inbox
    var editor: Editor?
    var error = ""
    var connection = ""
    private var activeRelay: Bool?
    var mode: RouteMode { profile?.mode ?? .auto }
    var remote: Bool { activeRelay ?? (mode == .relay || server.isEmpty && relay != nil) }
    var hasBothRoutes: Bool { !server.isEmpty && relay != nil }
    var server: String { profile?.server ?? "" }
    var relay: String? { profile?.relay }
    var paired: Bool { profile != nil }
    var watchID: String { "\(generation):\(path.last ?? ""):\(active)" }
    var here: [Pending] { pending.filter { $0.space == board?.space.id && $0.id != sending } }
    var canAct: Bool { !busy && online && active }
    var canNavigate: Bool { active && ready && board != nil && editor == nil && !busy }

    func activate() {
        guard !active else { return }
        active = true
        do {
            try finishRemoval()
            let saved: Profile? = try credentials.load("account")
            if let saved {
                guard !saved.id.isEmpty else { throw StorageFailure.corrupted }
                pending = try credentials.load("receipts-" + saved.id) ?? []
                target = saved.space
            }
            profile = saved
        } catch {
            profile = nil
            ready = false
            connection = removing == nil ? "无法打开钥匙串，请解锁设备后重试。" :
                "未能清理本机配对。请解锁设备后重试，并在管理端核对授权。"
            return
        }
        ready = true
        generation += 1
    }

    func reconnect() {
        guard active, !busy else { return }
        MelodyResetConnections()
        ticket += 1
        generation += 1
        online = false
        connection = ""
    }

    func suspend() {
        MelodyResetConnections()
        active = false
        created = nil
        checked = ""
        generation += 1
        ticket += 1
        editor = nil
        #if os(iOS)
        ready = ready && !paired && removing == nil
        #else
        ready = false
        #endif
        profile = nil
        activeRelay = nil
        board = nil
        pending = []
        scope = [:]
        online = false
        waiting = ""
        error = ""
        connection = ""
    }

    func pair(_ fields: Fields) async {
        guard !busy, !paired, active else { return }
        busy = true
        error = ""
        defer { busy = false }
        let response = await Client.exchange(fields)
        guard response.code == 200, let device = response.device else {
            error = response.message
            return
        }
        do {
            let next = Profile(credential: try JSONSerialization.data(withJSONObject: device), route: .auto)
            do { try credentials.save("account", next) }
            catch {
                _ = await Client.call(next, ["type": "logout"])
                throw error
            }
            if active {
                profile = next
                activeRelay = response.viaRelay
                pending = []
                target = ""
                generation += 1
            }
        } catch { self.error = "设备身份未保存，请解锁钥匙串，并在管理端核对授权。" }
    }

    func open(_ session: String) {
        guard board?.space.session(session) != nil else { return }
        #if os(macOS)
        path = [session]
        #else
        if let index = path.firstIndex(of: session) {
            path = Array(path.prefix(through: index))
        } else {
            path.append(session)
        }
        #endif
    }

    func showCreatedSession(_ id: String, in space: String) {
        guard active, board?.space.id == space, UUID(uuidString: id) != nil else { return }
        created = (id, space, generation)
        editor = nil
    }

    func editorDismissed() {
        guard let created else { return }
        self.created = nil
        guard active, editor == nil, generation == created.generation, board?.space.id == created.space else { return }
        path = [created.session]
    }

    func choose(_ space: String) {
        guard !busy, active, !space.isEmpty, space != target else { return }
        ticket += 1
        target = space
        path = []
        editor = nil
        board = nil
        scope = [:]
        error = ""
        connection = ""
        online = false
        page = .inbox
        generation += 1
    }

    func chooseRoute(_ route: RouteMode) {
        guard !busy, var next = profile, mode != route else { return }
        guard route != .direct || !next.server.isEmpty else { return }
        guard route != .relay || next.relay != nil && !relayChanged else { return }
        next.route = route
        next.remote = route == .relay
        do {
            try credentials.save("account", next)
            MelodyResetConnections()
            profile = next
            activeRelay = nil
            connection = ""
            online = false
            error = ""
            generation += 1
            ticket += 1
        } catch { self.error = "无法保存连接方式。请解锁设备。" }
    }

    func leave(local: Bool = false) async {
        guard !busy, let current = profile else { return }
        busy = true
        defer { busy = false }
        if !local {
            let reply = await Client.call(current, ["type": "logout"])
            guard reply.code == 200 || reply.code == 401 else { handle(reply); return }
        }
        clear(current)
    }

    private func finishRemoval() throws {
        guard let removing else { return }
        try credentials.remove("account")
        try credentials.remove("receipts-" + removing)
        self.removing = nil
    }

    private func clear(_ current: Profile) {
        let foreground = active
        removing = current.id
        suspend()
        path = []
        page = .inbox
        target = ""
        if foreground { activate() }
        else { try? finishRemoval() }
    }

    private func handle(_ response: Reply) {
        if response.code == 401, let profile {
            clear(profile)
            error = response.message
            return
        }
        if response.code == 202 {
            activeRelay = response.viaRelay
            waiting = response.value["fingerprint"] as? String ?? ""
            connection = ""
        } else if response.code >= 500 {
            online = false
            connection = response.message
            if response.relayChanged, var next = profile {
                next.relaySuspended = true
                profile = next
                do { try credentials.save("account", next) }
                catch { connection = "中继已变更，无法保存停用状态。请解锁设备并核对身份。" }
            }
            if response.code != 502 && !remote { return }
        } else {
            error = response.message
            return
        }
        editor = nil
        board = nil
        scope = [:]
        online = false
    }

    func refresh() async {
        guard let current = profile, active else { return }
        let session = path.last ?? ""
        ticket += 1
        let id = ticket
        let reply = await Client.call(current, ["type": "state", "space": target, "session": session])
        guard id == ticket, session == (path.last ?? ""), !Task.isCancelled else { return }
        if reply.code == 403 {
            board = nil
            scope = [:]
            online = false
            if !session.isEmpty { path = []; return }
            if !target.isEmpty { target = ""; generation += 1; return }
        }
        guard reply.code == 200 else { handle(reply); return }
        do {
            let data = try JSONSerialization.data(withJSONObject: reply.value)
            let state = try JSONDecoder().decode(Snapshot.self, from: data)
            guard let raw = reply.value["space"] as? Fields else { throw StorageFailure.corrupted }
            scope = raw
            board = state
            activeRelay = reply.viaRelay
            target = state.space.id
            online = true
            waiting = ""
            connection = ""
            if profile?.space != target || relayChanged != reply.relayChanged, var next = profile {
                next.space = target
                next.relaySuspended = reply.relayChanged
                if reply.relayChanged { profile = next }
                try credentials.save("account", next)
                profile = next
            }
        } catch {
            online = false
            connection = "无法读取空间或保存设备设置，请核对客户端版本。"
        }
    }

    func observe() async {
        guard active, profile != nil else { return }
        let context = watchID
        await refresh()
        while active, !Task.isCancelled, let current = profile, context == watchID {
            if let board, online {
                let revision = board.revision
                let observedTicket = ticket
                let change = await Client.call(current, ["type": "watch", "space": board.space.id, "revision": revision])
                guard context == watchID, !Task.isCancelled else { return }
                if self.board?.revision != revision || observedTicket != ticket { continue }
                if change.code != 200 { handle(change) }
                else if change.viaRelay != remote || change.value["changed"] as? Bool == true { await refresh() }
                try? await Task.sleep(for: .milliseconds(200))
            } else {
                try? await Task.sleep(for: .seconds(waiting.isEmpty ? 4 : 2))
                guard !Task.isCancelled, context == watchID else { return }
                await refresh()
            }
        }
    }

    private func persist(_ items: [Pending], for account: Profile) throws {
        try credentials.save("receipts-" + account.id, items)
        if profile?.id == account.id { pending = items }
    }

    func verify(_ item: Pending) async -> ReceiptStatus {
        guard canAct, let profile, here.contains(where: { $0.id == item.id }) else { return .uncertain }
        busy = true
        checked = ""
        defer { busy = false }
        let response = await Client.call(profile, ["type": "receipt", "space": item.space, "request": item.id])
        guard self.profile?.id == profile.id, item.space == board?.space.id else { return .uncertain }
        guard response.code == 200 else { handle(response); return .uncertain }
        if response.receipt == .recorded {
            do { try persist(pending.filter { $0.id != item.id }, for: profile) }
            catch {
                self.error = "已找到回执，但未能更新钥匙串。"
                return .uncertain
            }
            await refresh()
        } else if item.canDismiss(after: response.receipt, at: Date()) {
            checked = item.id
        }
        return response.receipt
    }

    func canDismiss(_ item: Pending) -> Bool {
        canAct && item.id == checked && here.contains { $0.id == item.id }
    }

    func dismissReceipt(_ item: Pending) {
        guard canDismiss(item), let profile else { return }
        do {
            try persist(pending.filter { $0.id != item.id }, for: profile)
            checked = ""
        } catch { self.error = "无法更新钥匙串，请稍后重试。" }
    }

    func seen(_ session: Session) async {
        guard let profile, let board, board.space.session(session.id)?.unread == true,
              let last = session.messages?.last, session.id == path.last, online else { return }
        let action = ["type": "seen", "session": session.id, "entry": last.id]
        let input: Fields = ["space": board.space.id, "request": UUID().uuidString, "action": action]
        _ = await Client.call(profile, ["type": "action", "input": input], scope: scope)
    }

    @discardableResult
    func perform(_ action: Fields) async -> Reply? {
        guard canAct, let account = profile, let board, let kind = action["type"] as? String else { return nil }
        busy = true
        error = ""
        checked = ""
        defer { sending = ""; busy = false }
        let space = board.space.id
        let tracked = kind != "pair"
        do {
            let digest = try Client.fingerprint(action)
            let prior = here.first { $0.fingerprint == digest }
            let item = Pending(id: prior?.id ?? UUID().uuidString.lowercased(), space: space, fingerprint: digest, date: Date())
            if tracked {
                sending = item.id
                try persist(pending.filter { $0.id != item.id } + [item], for: account)
            }
            let input: Fields = ["space": space, "request": item.id, "action": action]
            let reply = await Client.call(account, ["type": "action", "input": input], scope: scope)
            guard profile?.id == account.id, active else { return nil }
            if tracked, reply.code < 500, reply.code != 429, prior == nil || reply.code == 200 {
                try persist(pending.filter { $0.id != item.id }, for: account)
            }
            guard reply.code == 200 else {
                handle(reply)
                if reply.code == 409 { await refresh() }
                return nil
            }
            await refresh()
            guard self.board?.space.id == space, profile?.id == account.id else { return nil }
            return reply
        } catch { self.error = "无法安全保存请求记录，请核对原任务。"; return nil }
    }
}
