import SwiftUI

struct CreateSession: View {
    @Environment(Store.self) private var store
    let space: Workspace
    @State private var name = ""
    @State private var bot: String
    @State private var node: String
    @State private var project: String
    @State private var independent = true
    init(space: Workspace, initial: String) {
        self.space = space
        _bot = State(initialValue: initial)
        _node = State(initialValue: space.bot(initial)?.host ?? space.nodes.first?.id ?? "")
        _project = State(initialValue: space.bot(initial)?.project ?? space.nodes.first?.info.projects.first ?? "")
    }
    private var nodes: [Machine] {
        guard let choice = space.bot(bot) else { return space.nodes }
        return space.nodes.filter { choice.nodes.contains($0.id) && $0.info.projects.contains(choice.project) }
    }

    var body: some View {
        Form {
            if space.nodes.isEmpty {
                Text("请先在管理中确认执行设备。")
            } else {
                Section {
                    TextField("会话名称", text: $name).autocorrectionDisabled().accessibilityIdentifier("session-name")
                    Picker("归属", selection: $bot) {
                        Text("直接使用 Codex").tag("")
                        ForEach(space.activeBots) { Text($0.name).tag($0.id) }
                    }.onChange(of: bot) { _, id in
                        node = space.bot(id)?.host ?? nodes.first?.id ?? ""
                        project = space.bot(id)?.project ?? space.machine(node)?.info.projects.first ?? ""
                    }
                    Picker("执行设备", selection: $node) {
                        ForEach(nodes) { Text($0.name + " · " + $0.state).tag($0.id) }
                    }.onChange(of: node) { _, id in
                        project = space.bot(bot)?.project ?? space.machine(id)?.info.projects.first ?? ""
                    }
                    Picker("项目", selection: $project) {
                        ForEach(space.machine(node)?.info.projects ?? [], id: \.self) { Text($0).tag($0) }
                    }.disabled(!bot.isEmpty)
                    if bot.isEmpty { Toggle("保持独立会话", isOn: $independent) }
                } footer: {
                    if bot.isEmpty {
                        Text(independent ? "之后可在会话设置关联 Bot。" : "仅有一个符合设备和项目的 Bot 时自动关联。")
                    }
                }
                CommitButton("创建会话", enabled: !name.trimmed.isEmpty && !project.isEmpty && !node.isEmpty) {
                    let action: Fields = ["type":"session", "name":name.trimmed, "bot":bot, "node":node,
                                          "project":project, "independent":bot.isEmpty && independent]
                    if let result = await store.perform(action), let id = result.id {
                        store.showCreatedSession(id, in: space.id)
                    }
                }
            }
        }.navigationTitle("新建会话")
    }
}

struct SessionEditor: View {
    @Environment(Store.self) private var store
    let session: Session
    let space: Workspace
    @State private var name: String
    @State private var bot: String
    init(session: Session, space: Workspace) {
        self.session = session
        self.space = space
        _name = State(initialValue: session.name)
        _bot = State(initialValue: session.bot)
    }

    private var here: Session { space.session(session.id) ?? session }
    private var main: Bool { space.bot(here.bot)?.mainSession == session.id }
    var body: some View {
        Form {
            Section("执行位置") {
                LabeledContent("项目", value: here.project)
                LabeledContent("设备", value: space.machine(here.node)?.name ?? "不可用")
                LabeledContent("状态", value: here.status)
            }
            if here.recovered != true {
                Section {
                    TextField("会话名称", text: $name)
                    CommitButton("保存名称", enabled: !name.trimmed.isEmpty && name.trimmed != here.name) {
                        await submit(["type":"rename", "name":name.trimmed])
                    }
                }
                if here.parent == nil && !here.phase.active {
                    Section("关联 Bot") {
                        Picker("归属", selection: $bot) {
                            Text("保持独立").tag("")
                            ForEach(space.activeBots.filter { $0.nodes.contains(here.node) && $0.project == here.project }) { choice in
                                Text(choice.name).tag(choice.id)
                            }
                        }
                        CommitButton("修改归属", enabled: bot != here.bot) { await submit(["type":"associate","bot":bot]) }
                    }
                }
                if here.parent == nil && !here.bot.isEmpty && !here.closed && here.desktop == nil && here.imported == nil {
                    CommitButton(main ? "取消主会话" : "设为主会话") { await submit(["type":"main", "clear":main]) }
                }
                if !here.phase.active {
                    CommitButton(here.closed ? "重新打开" : "结束会话") { await submit(["type":"close","closed":!here.closed]) }
                }
            }
            Section("执行记录") {
                ForEach(space.work.filter { $0.session == here.id }.sorted { $0.updated > $1.updated }) { task in
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            PhaseText(phase: task.phase)
                            Spacer()
                            Text(task.delivered)
                        }.font(.caption)
                        if !task.goal.isEmpty { Text(task.goal) }
                        if let reason = task.reason { Text(reason).font(.footnote) }
                        if let result = task.confirmedResult {
                            Label("执行设备已回报结果 · " + result.date.formatted(), systemImage: "checkmark.seal")
                                .font(.caption).foregroundStyle(Color.melody)
                        } else {
                            Text("最近更新 · " + task.updated.date.formatted()).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }.navigationTitle("会话设置")
    }

    private func submit(_ changes: Fields) async {
        if await store.perform(changes.merging(["session":session.id]) { _, new in new }) != nil { store.editor = nil }
    }
}

struct VersionCheck: View {
    @Environment(Store.self) private var store
    let session: Session
    let space: Workspace
    @State private var version = ""
    @State private var selected = Set<String>()
    private var valid: Bool {
        [40, 64].contains(version.trimmed.count) && version.trimmed.allSatisfy(\.isHexDigit)
    }
    var body: some View {
        Form {
            Section("待验证的 Git 版本") {
                TextField("完整提交哈希", text: $version, axis: .vertical)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    #endif
                    .autocorrectionDisabled().font(.body.monospaced())
            }
            Section("目标设备") {
                ForEach(space.nodes.filter { space.bot(session.bot)?.nodes.contains($0.id) ?? true }) { node in
                    Toggle(node.name + " · " + node.state, isOn: membership($selected, node.id))
                }
            }
            CommitButton("验证版本", enabled: valid && !selected.isEmpty) {
                let action: Fields = ["type":"check","session":session.id,"version":version.trimmed.lowercased(),"nodes":selected.sorted()]
                if await store.perform(action) != nil { store.editor = nil }
            }
        }.navigationTitle("跨设备版本验证")
    }
}

struct ImportHistory: View {
    @Environment(Store.self) private var store
    let space: Workspace
    @State private var draft = UUID().uuidString.lowercased()
    private var nodes: [Machine] { space.nodes.filter { $0.allowNative && $0.info.native } }

    var body: some View {
        Form {
            Section {
                Text("从已授权项目查找桌面对话。选择导入的历史将同步给当前空间的获准客户端，不能从这里接管原任务。")
                if space.strict || nodes.isEmpty {
                    Text("需要在非严格隔离空间中，由本机和管理端分别开启历史访问。").foregroundStyle(.secondary)
                }
            }
            if !space.strict {
                ForEach(nodes) { node in
                    Section(node.name) {
                        ForEach(node.info.projects, id: \.self) { project in
                            Button(project, systemImage: "clock.arrow.circlepath") {
                                Task {
                                    let action: Fields = ["type":"discover","draft":draft,"node":node.id,"project":project]
                                    if let id = await store.perform(action)?.id {
                                        store.showCreatedSession(id, in: space.id)
                                    }
                                }
                            }.disabled(!store.canAct || !node.online)
                        }
                    }
                }
            }
        }.navigationTitle("查阅桌面历史")
    }
}
