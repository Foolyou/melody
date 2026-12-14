import AppKit
import SwiftUI

struct MacSession: ViewModifier {
    let store: Store

    func body(content: Content) -> some View {
        let events = NSWorkspace.shared.notificationCenter
        content
            .onReceive(events.publisher(for: NSWorkspace.sessionDidResignActiveNotification)) { _ in store.suspend() }
            .onReceive(events.publisher(for: NSWorkspace.willSleepNotification)) { _ in store.suspend() }
            .onReceive(events.publisher(for: NSWorkspace.screensDidSleepNotification)) { _ in store.suspend() }
            .onReceive(events.publisher(for: NSWorkspace.sessionDidBecomeActiveNotification)) { _ in resume() }
            .onReceive(events.publisher(for: NSWorkspace.screensDidWakeNotification)) { _ in resume() }
            .onReceive(events.publisher(for: NSWorkspace.didWakeNotification)) { _ in resume() }
    }

    private func resume() {
        if NSApp.isActive { store.activate() }
    }
}

struct MacCommands: Commands {
    let store: Store

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("新建会话") { store.editor = .create("") }
                .keyboardShortcut("n")
                .disabled(!store.canNavigate || !store.canAct)
        }
        CommandMenu("工作空间") {
            Group {
                Button("会话") { store.page = .inbox }.keyboardShortcut("1")
                Button("待办") { store.page = .pending }.keyboardShortcut("2")
                Button("Bot") { store.page = .bots }.keyboardShortcut("3")
                Button("管理") { store.page = .settings }.keyboardShortcut("4")
                Divider()
                Button("刷新工作空间") { Task { await store.refresh() } }.keyboardShortcut("r")
            }
            .disabled(!store.canNavigate)
        }
    }
}

struct MacWorkspace: View {
    @Environment(Store.self) private var store
    let board: Snapshot
    private var space: Workspace { board.space }
    private var count: Int {
        let tasks = space.pending.count + store.here.count
        guard board.me.owner else { return tasks }
        return tasks + board.clients.filter { $0.pending == true }.count +
            space.machines.filter { !$0.revoked && !$0.approved }.count
    }

    var body: some View {
        @Bindable var state = store
        NavigationSplitView {
            VStack(spacing: 0) {
                HStack(spacing: 10) {
                    Mark(size: 32)
                    Menu {
                        ForEach(board.spaces) { item in
                            Button { store.choose(item.id) } label: {
                                if item.id == space.id { Label(item.name, systemImage: "checkmark") }
                                else { Text(item.name) }
                            }
                        }
                        if board.me.owner {
                            Divider()
                            Button("新建空间", systemImage: "plus") { store.editor = .space(true) }
                        }
                    } label: {
                        Text(space.name).font(.headline).lineLimit(1)
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize(horizontal: false, vertical: true)
                    .disabled(store.busy)
                    .accessibilityIdentifier("spaces")
                    Spacer(minLength: 4)
                    Button("新建会话", systemImage: "square.and.pencil") { store.editor = .create("") }
                        .labelStyle(.iconOnly).buttonStyle(.borderless)
                        .help("新建会话 (⌘N)").accessibilityIdentifier("new")
                        .disabled(!store.canAct)
                    if board.me.owner {
                        Menu {
                            Button("新建 Bot", systemImage: "waveform") { store.editor = .bot(nil) }
                            Button("查阅桌面历史", systemImage: "clock.arrow.circlepath") { store.editor = .history }
                            Button("接入 Node", systemImage: "desktopcomputer") { store.editor = .invite(true) }
                        } label: {
                            Image(systemName: "ellipsis.circle").accessibilityLabel("更多操作")
                        }
                        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                        .disabled(!store.canAct)
                    }
                }
                .padding(.horizontal, 14).padding(.vertical, 10)
                Picker("工作空间", selection: $state.page) {
                    Text("会话").tag(Page.inbox)
                    Text(count == 0 ? "待办" : "待办 \(count)").tag(Page.pending)
                    Text("Bot").tag(Page.bots)
                    Text("管理").tag(Page.settings)
                }
                .labelsHidden().pickerStyle(.segmented)
                .padding(.horizontal, 12).padding(.bottom, 10)
                Divider()
                Group {
                    switch store.page {
                    case .inbox: Inbox(space: space)
                    case .pending: PendingList(board: board)
                    case .bots: Bots(space: space, owner: board.me.owner)
                    case .settings: Settings(board: board)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .scrollContentBackground(.hidden)
                Divider()
                HStack {
                    Circle().fill(store.online ? Color.melody : Color.amber).frame(width: 7, height: 7)
                    Text(store.online ? (store.remote ? "中继连接" : "直连") : "已断开")
                    Spacer()
                    Button("刷新", systemImage: "arrow.clockwise") { Task { await store.refresh() } }
                        .labelStyle(.iconOnly).buttonStyle(.borderless)
                        .disabled(store.busy).help("刷新工作空间 (⌘R)")
                }
                .font(.callout).foregroundStyle(.secondary)
                .padding(.horizontal, 16).padding(.vertical, 10)
            }
            .navigationSplitViewColumnWidth(min: 310, ideal: 355, max: 490)
        } detail: {
            if let id = store.path.last {
                SessionScreen(id: id)
                    .id(id)
                    .frame(minWidth: 490)
            } else {
                ContentUnavailableView {
                    Mark(size: 74)
                    Text("选择会话").font(.title2.weight(.semibold))
                } description: {
                    Text("从左侧打开项目会话，或查看等待你处理的请求。")
                } actions: {
                    if !space.nodes.isEmpty {
                        Button("新建会话") { store.editor = .create("") }
                            .buttonStyle(.borderedProminent).disabled(!store.canAct)
                    } else {
                        Button("查看执行设备") { store.page = .settings }.buttonStyle(.borderedProminent)
                    }
                    if count > 0 { Button("查看待办") { store.page = .pending } }
                }
                .navigationTitle("Melody")
            }
        }
        .navigationSplitViewStyle(.balanced)
        .id(space.id)
    }
}
