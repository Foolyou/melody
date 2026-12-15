import SwiftUI

@main
struct MelodyApp: App {
    @State private var store = Store()

    #if os(iOS)
    init() {
        let segments = UISegmentedControl.appearance()
        segments.selectedSegmentTintColor = UIColor(named: "NoteBlue")
        let ink = UIColor(named: "NoteInk") ?? .black
        segments.setTitleTextAttributes([.foregroundColor: ink], for: .selected)
    }
    #endif

    var body: some Scene {
        #if os(macOS)
        Window("Melody", id: "workspace") {
            WorkspaceScene(store: store)
                .frame(minWidth: 880, minHeight: 620)
                .modifier(MacSession(store: store))
        }
        .defaultSize(width: 1120, height: 760)
        .commands {
            SidebarCommands()
            MacCommands(store: store)
        }
        #else
        WindowGroup { WorkspaceScene(store: store) }
        #endif
    }
}

private struct WorkspaceScene: View {
    let store: Store
    #if os(iOS)
    @State private var visible = false

    private func resume() {
        store.activate()
        visible = true
    }
    #else
    @Environment(\.scenePhase) private var phase
    private var visible: Bool { phase == .active }
    #endif

    var body: some View {
        ZStack {
            Root()
                .environment(store)
                .tint(.melody)
                .accessibilityHidden(!visible)
            if !visible { Curtain() }
        }
        #if os(iOS)
        .onAppear {
            if UIApplication.shared.applicationState == .active { resume() }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.willResignActiveNotification)) { _ in
            visible = false
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didEnterBackgroundNotification)) { _ in
            visible = false
            store.suspend()
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in
            resume()
        }
        #else
        .onChange(of: phase, initial: true) { _, next in
            if next == .active { store.activate() }
            if next == .background { store.suspend() }
        }
        #endif
    }
}

extension Color {
    static let melody = Color("AccentColor")
    static let melodyFill = Color("NoteBlue")
    static let melodyInk = Color("NoteInk")
    #if os(macOS)
    static let canvas = Color(nsColor: .windowBackgroundColor)
    static let paper = Color(nsColor: .controlBackgroundColor)
    static let unreadBorder = Color(nsColor: .textBackgroundColor)
    static let amber = Color(nsColor: .systemOrange)
    #else
    static let unreadBorder = Color(uiColor: .systemBackground)
    static let canvas = Color(uiColor: .systemGroupedBackground)
    static let paper = Color(uiColor: .secondarySystemGroupedBackground)
    static let amber = Color(uiColor: UIColor { traits in
        traits.userInterfaceStyle == .dark ? .systemOrange : UIColor(red: 0.64, green: 0.35, blue: 0.045, alpha: 1)
    })
    #endif
}

private struct MelodyPrimaryStyle: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    @Environment(\.controlSize) private var size

    private var height: CGFloat {
        #if os(macOS)
        size == .large ? 42 : 30
        #else
        size == .large ? 52 : 44
        #endif
    }

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .fontWeight(.semibold)
            .foregroundStyle(enabled ? Color.melodyInk : Color.secondary)
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
            .frame(minHeight: height)
            .background {
                Capsule().fill(enabled ? Color.melodyFill : Color.secondary.opacity(0.14))
                    .overlay(Capsule().fill(.white.opacity(configuration.isPressed ? 0.16 : 0)))
            }
            .contentShape(Capsule())
    }
}

extension View {
    func melodyPrimary() -> some View {
        buttonStyle(MelodyPrimaryStyle())
    }
}

struct Mark: View {
    var size: CGFloat = 48
    var body: some View {
        Image("MelodyMark")
            .renderingMode(.original)
            .resizable()
            .frame(width: size, height: size)
            .clipShape(RoundedRectangle(cornerRadius: size * 0.23, style: .continuous))
            .accessibilityHidden(true)
    }
}

struct Curtain: View {
    var body: some View {
        ZStack { Color.canvas.ignoresSafeArea(); Mark(size: 70) }
    }
}

struct Root: View {
    @Environment(Store.self) private var store

    var body: some View {
        @Bindable var state = store
        Group {
            if !store.ready {
                if store.connection.isEmpty { Curtain() }
                else { ConnectionProblem() }
            } else if !store.paired {
                Pairing()
            } else if !store.waiting.isEmpty {
                Waiting()
            } else if let board = store.board {
                Group {
                    #if os(macOS)
                    MacWorkspace(board: board)
                    #else
                    NavigationStack(path: $state.path) {
                        Home(board: board)
                            .navigationDestination(for: String.self) { id in
                                SessionScreen(id: id)
                            }
                    }
                    #endif
                }
                .sheet(item: $state.editor, onDismiss: { store.editorDismissed() }) { editor in
                    EditorScreen(editor: editor)
                }
                .safeAreaInset(edge: .top, spacing: 0) {
                    if !store.connection.isEmpty { NetworkNotice() }
                }
            } else if !store.connection.isEmpty || !store.error.isEmpty {
                ConnectionProblem()
            } else {
                ProgressView("正在同步会话…")
            }
        }
        .task(id: store.watchID) { await store.observe() }
        .alert("操作未完成", isPresented: Binding(
            get: { !store.error.isEmpty && store.editor == nil },
            set: { if !$0 { store.error = "" } }
        )) { Button("知道了", role: .cancel) {} } message: { Text(store.error) }
    }
}

struct NetworkNotice: View {
    @Environment(Store.self) private var store
    var body: some View {
        HStack {
            Image(systemName: "wifi.exclamationmark")
            Text(store.connection).font(.footnote)
            Spacer()
            Button("重试") { store.reconnect() }.disabled(store.busy).font(.subheadline.bold())
        }
        .padding(12).background(Color.amber.opacity(0.12))
    }
}

struct ConnectionProblem: View {
    @Environment(Store.self) private var store
    var body: some View {
        ContentUnavailableView {
            Label("暂时无法同步", systemImage: "wifi.exclamationmark")
        } description: {
            Text(store.connection.isEmpty ? store.error : store.connection)
        } actions: {
            Button("重新连接") {
                if !store.ready { store.suspend(); store.activate() }
                else { store.reconnect() }
            }.melodyPrimary().disabled(store.busy)
            if store.hasBothRoutes {
                if store.mode != .auto { Button("自动选择连接") { store.chooseRoute(.auto) } }
                if store.remote {
                    Button("切回直连") { store.chooseRoute(.direct) }
                } else if !store.relayChanged {
                    Button("通过中继连接") { store.chooseRoute(.relay) }
                }
            }
            if store.paired { ForgetButton() }
        }
    }
}

struct ForgetButton: View {
    @Environment(Store.self) private var store
    @State private var confirm = false
    var body: some View {
        Button("移除此机配对", role: .destructive) { confirm = true }
            .confirmationDialog("仅移除这台设备的凭据？", isPresented: $confirm, titleVisibility: .visible) {
                Button("仅从本机移除", role: .destructive) { Task { await store.leave(local: true) } }
            } message: {
                Text("还需在其他管理端撤销该授权。移除后，未核对的请求编号也会清除。")
            }
    }
}
