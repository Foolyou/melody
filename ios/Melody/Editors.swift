import SwiftUI

struct CommitButton: View {
    @Environment(Store.self) private var store
    let title: String
    let enabled: Bool
    let submit: @MainActor () async -> Void
    init(_ title: String, enabled: Bool = true, submit: @escaping @MainActor () async -> Void) {
        self.title = title
        self.enabled = enabled
        self.submit = submit
    }
    var body: some View {
        Button { Task { await submit() } } label: {
            HStack {
                if store.busy { ProgressView() }
                Text(title).fontWeight(.semibold)
            }.frame(maxWidth: .infinity)
        }
        .disabled(!enabled || !store.canAct)
        .accessibilityIdentifier("commit")
    }
}

struct SpaceEditor: View {
    @Environment(Store.self) private var store
    let new: Bool
    @State private var name: String
    @State private var strict: Bool
    init(space: Workspace, new: Bool) {
        self.new = new
        _name = State(initialValue: new ? "" : space.name)
        _strict = State(initialValue: new ? false : space.strict)
    }
    var body: some View {
        Form {
            Section {
                TextField("空间名称", text: $name)
                Toggle("严格隔离", isOn: $strict)
            } footer: {
                Text("空间之间不共享会话、设备权限或 Bot。开启后，无法核实隔离的执行任务会被阻止。")
            }
            CommitButton(new ? "创建空间" : "保存", enabled: !name.trimmed.isEmpty) {
                if let reply = await store.perform(["type":new ? "newSpace" : "editSpace", "name":name.trimmed, "strict":strict]) {
                    store.editor = nil
                    if new, let id = reply.id { store.choose(id) }
                }
            }
        }.navigationTitle(new ? "新建空间" : "编辑空间")
    }
}

struct DeviceEditor: View {
    @Environment(Store.self) private var store
    let item: Machine
    let board: Snapshot
    @State private var model: Bool
    @State private var history: Bool
    @State private var busy: Bool
    @State private var tags: String
    @State private var verified = false
    @State private var revoke = false

    init(item: Machine, board: Snapshot) {
        self.item = item
        self.board = board
        _model = State(initialValue: item.allowModel)
        _history = State(initialValue: item.allowNative)
        _busy = State(initialValue: item.busy)
        _tags = State(initialValue: item.tags.joined(separator: "，"))
    }

    private var changed: Bool {
        guard let live = board.space.machine(item.id) else { return true }
        return live.revoked || live.fingerprint != item.fingerprint || live.info.profile != item.info.profile ||
            live.info.native != item.info.native || live.info.projects != item.info.projects || live.info.write != item.info.write
    }

    var body: some View {
        Form {
            Section("设备身份") {
                LabeledContent("状态", value: board.space.machine(item.id)?.state ?? "不可用")
                LabeledContent("系统", value: item.info.os)
                LabeledContent("运行环境", value: item.info.status + " " + item.info.version)
                if let pin = item.fingerprint {
                    Text(pin).font(.subheadline.monospaced()).privacySensitive()
                }
                if !item.approved && board.me.owner {
                    Toggle("已在执行设备核对指纹", isOn: $verified)
                }
                if changed { Text("设备配置已变更，请关闭后重新核对。").foregroundStyle(.red) }
            }
            Section("项目与能力") {
                LabeledContent("项目", value: list(item.info.projects))
                LabeledContent("工具", value: list(item.info.tools))
                LabeledContent("已验证能力", value: list(item.info.available))
                LabeledContent("设备声明", value: list(item.info.features))
                LabeledContent("本机写入", value: item.info.write ? "允许" : "未开放")
                if board.me.owner { TextField("补充标签，用逗号分隔", text: $tags) }
            }
            if board.me.owner {
                Section {
                    Toggle("允许向模型发送内容", isOn: $model)
                    Toggle("允许同步桌面历史", isOn: $history).disabled(!item.info.native)
                    Toggle("暂停分配新任务", isOn: $busy)
                } footer: {
                    Text("模型调用可能发送项目背景和任务内容。导入的桌面历史对当前空间的获准客户端可见。")
                }
                CommitButton(item.approved ? "保存权限" : "确认接入",
                             enabled: !changed && (item.approved || verified && item.fingerprint != nil && item.online)) {
                    let action: Fields = ["type":"manage","node":item.id,"allowModel":model,"allowNative":history,
                                          "busy":busy,"tags":tags.items]
                    if await store.perform(action) != nil { store.editor = nil }
                }
                Button("撤销设备", role: .destructive) { revoke = true }.disabled(!store.canAct)
            }
        }
        .navigationTitle(item.name)
        .confirmationDialog("撤销执行设备？", isPresented: $revoke, titleVisibility: .visible) {
            Button("撤销", role: .destructive) {
                Task {
                    if await store.perform(["type":"revokeNode","node":item.id]) != nil { store.editor = nil }
                }
            }
        } message: { Text("新任务将无法使用这台设备。正在进行的工作需单独核实。") }
    }
    private func list(_ items: [String]) -> String { items.isEmpty ? "无" : items.joined(separator: "、") }
}

struct BotEditor: View {
    @Environment(Store.self) private var store
    let space: Workspace
    let bot: Bot?
    @State private var name: String
    @State private var host: String
    @State private var project: String
    @State private var persona: String
    @State private var memory: String
    @State private var requires: String
    @State private var preferred: String
    @State private var nodes: Set<String>
    @State private var partners: Set<String>

    init(space: Workspace, bot: Bot?) {
        self.space = space
        self.bot = bot
        let first = space.nodes.first
        _host = State(initialValue: bot?.recovered == true ? first?.id ?? "" : bot?.host ?? first?.id ?? "")
        _project = State(initialValue: bot?.project ?? first?.info.projects.first ?? "")
        _name = State(initialValue: bot?.name ?? "")
        _persona = State(initialValue: bot?.persona ?? "")
        _memory = State(initialValue: bot?.memory ?? "")
        _requires = State(initialValue: bot?.requires.joined(separator: "，") ?? "")
        _preferred = State(initialValue: bot?.preferred ?? "")
        _nodes = State(initialValue: Set(bot?.nodes ?? []))
        _partners = State(initialValue: Set(bot?.partners ?? []))
    }

    private var allowed: [Machine] { space.nodes.filter { $0.id == host || nodes.contains($0.id) } }
    var body: some View {
        Form {
            if space.nodes.isEmpty {
                Text("先在管理页确认一台执行设备。")
            } else {
                Section("项目") {
                    TextField("Bot 名称", text: $name)
                    Picker("承载设备", selection: $host) {
                        ForEach(space.nodes) { Text($0.name).tag($0.id) }
                    }.disabled(bot != nil && bot?.recovered != true)
                        .onChange(of: host) { _, id in
                            if bot == nil { project = space.machine(id)?.info.projects.first ?? "" }
                            preferred = ""
                        }
                    Picker("项目", selection: $project) {
                        ForEach(space.machine(host)?.info.projects ?? [], id: \.self) { Text($0).tag($0) }
                    }.disabled(bot != nil)
                }
                Section("持续背景") {
                    TextField("身份与项目背景", text: $persona, axis: .vertical).lineLimit(2...8)
                    TextField("项目记忆与已确认的决定", text: $memory, axis: .vertical).lineLimit(2...10)
                }
                Section("执行范围") {
                    ForEach(space.nodes) { node in
                        if node.id == host {
                            Label(node.name + " · 承载设备", systemImage: "checkmark.circle.fill")
                        } else {
                            Toggle(node.name, isOn: membership($nodes, node.id))
                        }
                    }
                    Picker("常用设备", selection: $preferred) {
                        Text("自动选择").tag("")
                        ForEach(allowed) { Text($0.name).tag($0.id) }
                    }
                    .onChange(of: nodes) { _, _ in
                        if !allowed.contains(where: { $0.id == preferred }) { preferred = "" }
                    }
                    TextField("所需能力，用逗号分隔", text: $requires)
                }
                let peers = space.activeBots.filter { $0.id != bot?.id }
                if !peers.isEmpty {
                    Section("允许委派给") {
                        ForEach(peers) { peer in Toggle(peer.name, isOn: membership($partners, peer.id)) }
                    }
                }
                CommitButton("保存 Bot", enabled: !name.trimmed.isEmpty && !project.isEmpty && !host.isEmpty) {
                    let command: Fields = [
                        "type":"saveBot", "bot":bot?.id ?? "", "name":name.trimmed, "host":host, "project":project,
                        "nodes":allowed.map(\.id), "preferred":preferred, "requires":requires.items,
                        "partners":peers.filter { partners.contains($0.id) }.map(\.id),
                        "persona":persona.trimmed, "memory":memory.trimmed
                    ]
                    if await store.perform(command) != nil { store.editor = nil }
                }
            }
        }.navigationTitle(bot == nil ? "新建 Bot" : "配置 Bot")
    }
}

func membership(_ set: Binding<Set<String>>, _ id: String) -> Binding<Bool> {
    Binding(get: { set.wrappedValue.contains(id) }, set: { enabled in
        if enabled { set.wrappedValue.insert(id) } else { set.wrappedValue.remove(id) }
    })
}
