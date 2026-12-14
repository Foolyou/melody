import SwiftUI

@main
struct MelodyApp: App {
    @State private var store = Store()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            Root()
                .environment(store)
                .tint(.melody)
                .onChange(of: phase, initial: true) { _, next in
                    if next == .active { store.activate() }
                    if next == .background { store.suspend() }
                }
                .overlay { if phase != .active { Curtain() } }
        }
    }
}

extension Color {
    static let melody = Color(uiColor: UIColor { traits in
        traits.userInterfaceStyle == .dark ?
        UIColor(red: 0.41, green: 0.86, blue: 0.72, alpha: 1) :
        UIColor(red: 0.065, green: 0.38, blue: 0.31, alpha: 1)
    })
    static let pine = Color(red: 0.078, green: 0.388, blue: 0.325)
    static let canvas = Color(uiColor: .systemGroupedBackground)
    static let paper = Color(uiColor: .secondarySystemGroupedBackground)
    static let amber = Color(uiColor: UIColor { traits in
        traits.userInterfaceStyle == .dark ? .systemOrange : UIColor(red: 0.64, green: 0.35, blue: 0.045, alpha: 1)
    })
}

struct Wave: Shape {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 8, y: 27))
        p.addCurve(to: CGPoint(x: 16, y: 15), control1: CGPoint(x: 12, y: 27), control2: CGPoint(x: 12, y: 15))
        p.addCurve(to: CGPoint(x: 22, y: 34), control1: CGPoint(x: 20, y: 15), control2: CGPoint(x: 18, y: 34))
        p.addCurve(to: CGPoint(x: 30, y: 10), control1: CGPoint(x: 26, y: 34), control2: CGPoint(x: 26, y: 10))
        p.addCurve(to: CGPoint(x: 35, y: 31), control1: CGPoint(x: 34, y: 10), control2: CGPoint(x: 31, y: 31))
        p.addCurve(to: CGPoint(x: 40, y: 24), control1: CGPoint(x: 37, y: 31), control2: CGPoint(x: 38, y: 26))
        return p.applying(CGAffineTransform(scaleX: rect.width / 48, y: rect.height / 48))
    }
}

struct Mark: View {
    var size: CGFloat = 48
    var body: some View {
        Wave().stroke(Color(red: 0.976, green: 1, blue: 0.922),
                      style: StrokeStyle(lineWidth: size * 0.073, lineCap: .round))
            .frame(width: size, height: size)
            .background(Color.pine, in: RoundedRectangle(cornerRadius: size * 0.29, style: .continuous))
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
                NavigationStack(path: $state.path) {
                    Home(board: board)
                        .navigationDestination(for: String.self) { id in
                            SessionScreen(id: id)
                        }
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
            Button("重试") { Task { await store.refresh() } }.font(.subheadline.bold())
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
                else { Task { await store.refresh() } }
            }.buttonStyle(.borderedProminent)
            if store.remote || store.relay != nil && !store.relayChanged {
                Button(store.remote ? "切回直连" : "通过中继连接") { store.switchRoute() }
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
            .confirmationDialog("仅移除这台手机的凭据？", isPresented: $confirm, titleVisibility: .visible) {
                Button("仅从本机移除", role: .destructive) { Task { await store.leave(local: true) } }
            } message: {
                Text("还需在其他管理端撤销该授权。移除后，未核对的请求编号也会清除。")
            }
    }
}
