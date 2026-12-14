import SwiftUI

struct Settings: View {
    @Environment(Store.self) private var store
    let board: Snapshot
    @State private var logout = false
    var space: Workspace { board.space }
    var connectionLabel: String { store.online ? (store.remote ? "中继连接" : "直连") : "未连接" }
    var body: some View {
        List {
            Section("当前空间") {
                LabeledContent(space.name, value: board.me.owner ? "管理员" : "成员")
                if board.me.owner {
                    Button("编辑空间", systemImage: "square.and.pencil") { store.editor = .space(false) }
                    Button("新建空间", systemImage: "plus") { store.editor = .space(true) }
                }
                if space.strict {
                    Text("严格隔离已开启。无法确认执行环境隔离时，任务会被阻止。").font(.footnote).foregroundStyle(.secondary)
                }
            }
            Section("连接与身份") {
                LabeledContent("当前连接", value: connectionLabel)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("当前连接")
                    .accessibilityValue(connectionLabel)
                    .accessibilityIdentifier("current-route")
                if store.hasBothRoutes {
                    Picker("连接方式", selection: Binding(get: { store.mode }, set: { store.chooseRoute($0) })) {
                        ForEach(RouteMode.allCases, id: \.self) { route in
                            Text(route.label).tag(route)
                        }
                    }
                    .pickerStyle(.segmented)
                    .disabled(store.busy)
                    .accessibilityIdentifier("route")
                    if store.mode == .auto && !store.relayChanged {
                        Text("优先直连，不可达时自动使用中继。").font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
            Section("执行设备") {
                ForEach(space.machines.filter { !$0.revoked }) { machine in
                    Button { store.editor = .device(machine) } label: {
                        HStack {
                            Image(systemName: "desktopcomputer").foregroundStyle(Color.melody)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(machine.name)
                                Text(machine.info.os + " · " + machine.info.status).font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Text(machine.state).foregroundStyle(machine.approved && machine.online ? Color.melody : .secondary)
                                .font(.subheadline)
                            Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                        }.contentShape(Rectangle())
                    }.buttonStyle(.plain)
                }
                if board.me.owner {
                    Button("接入 Node", systemImage: "plus") { store.editor = .invite(true) }
                }
            }
            Section("已配对的客户端") {
                ForEach(board.clients) { client in
                    ClientRow(client: client, current: board.me)
                }
                if board.me.owner {
                    Button("邀请客户端加入此空间", systemImage: "person.badge.plus") { store.editor = .invite(false) }
                }
            }
            Section("身份与回执") {
                if !store.server.isEmpty {
                    LabeledContent("直连地址", value: store.server).font(.subheadline).privacySensitive()
                }
                VStack(alignment: .leading, spacing: 8) {
                    Text("协调端指纹").font(.caption).foregroundStyle(.secondary)
                    Text(verbatim: board.security.pin).font(.subheadline.monospaced())
                }.privacySensitive()
                if let relay = store.relay {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("中继 · " + relayState).font(.caption).foregroundStyle(.secondary)
                        Text(verbatim: relay).font(.subheadline.monospaced())
                        if let pin = board.security.relayPin { Text(verbatim: pin).font(.caption.monospaced()) }
                    }.privacySensitive()
                }
                if store.relayChanged { Text("中继已变更，请从可信网络核对并重新配对。").foregroundStyle(Color.amber) }
                Button("操作回执", systemImage: "checkmark.seal") { store.editor = .receipts }
            }
            Section {
                Button("退出并撤销本机授权", role: .destructive) { logout = true }.disabled(store.busy)
                    .accessibilityIdentifier("logout")
                ForgetButton()
            }
        }
        .refreshable { await store.refresh() }
        .confirmationDialog("退出后需重新配对。", isPresented: $logout, titleVisibility: .visible) {
            Button("确认退出", role: .destructive) { Task { await store.leave() } }
        } message: { Text("撤销后这台设备无法继续访问。已经开始的工作请在原设备核对。") }
    }

    var relayState: String {
        switch board.security.relay {
        case "verified": "已核验"
        case "connecting": "正在连接"
        case "offline": "离线"
        case "disabled": "未启用"
        case "identity": "身份验证失败"
        default: "待确认"
        }
    }
}

struct ClientRow: View {
    @Environment(Store.self) private var store
    let client: Account
    let current: Account
    @State private var revoke = false
    @State private var verify = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label(client.name, systemImage: "laptopcomputer.and.iphone")
                Spacer()
                Text(client.id == current.id ? "本机" : client.pending == true ? "待确认" : client.owner ? "管理员" : "成员")
                    .foregroundStyle(.secondary).font(.subheadline)
            }
            if let fingerprint = client.fingerprint {
                Text(fingerprint).font(.subheadline.monospaced()).privacySensitive()
            }
            if current.owner && client.id != current.id {
                HStack {
                    if client.pending == true {
                        Button("核对指纹") { verify = true }.buttonStyle(.borderedProminent)
                    }
                    Button("撤销访问", role: .destructive) { revoke = true }.buttonStyle(.bordered)
                }.disabled(!store.canAct)
            }
        }
        .alert("与申请设备的指纹一致？", isPresented: $verify) {
            Button("一致，允许加入") {
                if let fingerprint = client.fingerprint {
                    Task { await store.perform(["type":"confirmClient","client":client.id,"fingerprint":fingerprint]) }
                }
            }
            Button("取消", role: .cancel) {}
        } message: { Text(client.fingerprint ?? "无法核对身份") }
        .confirmationDialog("撤销 \(client.name) 的访问？", isPresented: $revoke, titleVisibility: .visible) {
            Button("撤销", role: .destructive) { Task { await store.perform(["type":"revokeClient","client":client.id]) } }
        }
    }
}

struct EditorScreen: View {
    @Environment(Store.self) private var store
    @Environment(\.scenePhase) private var phase
    let editor: Editor

    var body: some View {
        NavigationStack {
            if let board = store.board {
                editorView(board)
                    #if os(iOS)
                    .navigationBarTitleDisplayMode(.inline)
                    #endif
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("关闭") { store.editor = nil }.disabled(store.busy)
                        }
                    }
                    .safeAreaInset(edge: .bottom) {
                        if !store.connection.isEmpty { NetworkNotice() }
                    }
            }
        }
        #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 500, idealWidth: 560, minHeight: 425, idealHeight: 570)
        #endif
        .interactiveDismissDisabled(store.busy)
        .alert("操作未完成", isPresented: Binding(
            get: { !store.error.isEmpty },
            set: { if !$0 { store.error = "" } }
        )) { Button("知道了", role: .cancel) {} } message: { Text(store.error) }
        .overlay { if phase != .active { Curtain() } }
    }

    @ViewBuilder func editorView(_ board: Snapshot) -> some View {
        switch editor {
        case .space(let new): SpaceEditor(space: board.space, new: new)
        case .device(let node): DeviceEditor(item: node, board: board)
        case .bot(let bot): BotEditor(space: board.space, bot: bot)
        case .session(let session): SessionEditor(session: session, space: board.space)
        case .create(let bot): CreateSession(space: board.space, initial: bot)
        case .invite(let node): Invitation(node: node, space: board.space)
        case .check(let session): VersionCheck(session: session, space: board.space)
        case .history: ImportHistory(space: board.space)
        case .receipts: Receipts()
        }
    }
}

struct Invitation: View {
    @Environment(Store.self) private var store
    let node: Bool
    let space: Workspace
    @State private var code = ""
    @State private var expiry = Date.distantPast

    var body: some View {
        Form {
            Section {
                Text(node ? "在另一台电脑上启动 Manager，按提示输入配对码。接入后仍需在管理页确认设备权限。" :
                     "新客户端只能访问「\(space.name)」。请当面核对新设备展示的指纹，再允许加入。")
                if let relay = store.relay, !store.relayChanged {
                    LabeledContent("中继地址", value: relay)
                }
                if !store.server.isEmpty { LabeledContent("直连地址", value: store.server) }
                if let pin = store.board?.security.pin {
                    Text("协调端指纹").font(.footnote).foregroundStyle(.secondary)
                    Text(verbatim: pin).font(.body.monospaced())
                }
            }
            if !code.isEmpty {
                TimelineView(.periodic(from: .now, by: 1)) { timeline in
                    VStack(spacing: 10) {
                        if timeline.date < expiry {
                            Text(code).font(.title.monospaced().bold())
                            Text(expiry, style: .timer).font(.footnote.monospacedDigit())
                        } else { Text("配对码已过期") }
                    }.frame(maxWidth: .infinity)
                }
            }
            Section {
                Button(code.isEmpty ? "生成一次性配对码" : "重新生成") {
                    Task {
                        guard let reply = await store.perform(["type":"pair","target":node ? "node" : "client"]),
                              let value = reply.value["code"] as? String,
                              let deadline = reply.value["expires"] as? NSNumber else { return }
                        code = value
                        expiry = deadline.int64Value.date
                    }
                }.disabled(!store.canAct)
            } footer: {
                Text("十分钟内有效，仅限一次。重新生成会使上一个同类配对码失效。")
            }
        }.navigationTitle(node ? "接入 Node" : "邀请客户端").privacySensitive()
    }
}

struct Receipts: View {
    @Environment(Store.self) private var store
    @State private var note = ""
    @State private var removal: Pending?
    var body: some View {
        List {
            Section {
                if !note.isEmpty { Text(note) }
                if store.here.isEmpty { Text("当前空间没有待核对的操作。").foregroundStyle(.secondary) }
                ForEach(store.here) { item in
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            VStack(alignment: .leading) {
                                Text(item.date.formatted(date: .abbreviated, time: .standard))
                                Text(item.id.prefix(8)).font(.caption.monospaced())
                            }
                            Spacer()
                            Button("核对回执") {
                                Task {
                                    switch await store.verify(item) {
                                    case .recorded: note = "协调端已记录，请查看原会话的执行状态。"
                                    case .absent:
                                        note = store.canDismiss(item) ? "未查到记录。请先核对原会话和执行设备。" :
                                            "暂未查到记录。请在提交两分钟后再次核对。"
                                    case .uncertain: note = "无法确认。请检查连接和原会话，避免重复执行。"
                                    }
                                }
                            }.buttonStyle(.borderless).disabled(!store.canAct)
                        }
                        if store.canDismiss(item) {
                            Button("已核实，移除本机记录", role: .destructive) { removal = item }
                                .buttonStyle(.borderless)
                        }
                    }
                }
            } footer: { Text("回执只能确认协调端是否记录了请求。设备送达和执行结果以原会话为准。") }
        }.navigationTitle("操作回执")
        .confirmationDialog("已在原会话和执行设备上核对？", isPresented: Binding(
            get: { removal != nil },
            set: { if !$0 { removal = nil } }
        ), titleVisibility: .visible, presenting: removal) { item in
            Button("移除本机记录", role: .destructive) {
                store.dismissReceipt(item)
                note = ""
            }
            Button("取消", role: .cancel) {}
        } message: { _ in
            Text("移除不会中止任务。之后提交相同操作会生成新请求，可能导致重复执行。")
        }
    }
}
