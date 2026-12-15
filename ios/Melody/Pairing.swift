import SwiftUI

struct Pairing: View {
    @Environment(Store.self) private var store
    @State private var address = ""
    @State private var viaRelay = true
    @State private var pin = ""
    @State private var code = ""
    #if os(macOS)
    @State private var name = "我的 Mac"
    #else
    @Environment(\.scenePhase) private var phase
    @State private var name = "我的 iPhone"
    #endif
    @FocusState private var focus: Field?
    enum Field { case address, pin, code, name }

    var body: some View {
        #if os(macOS)
        NavigationStack { form }
        #else
        form
        #endif
    }

    private var form: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    HStack(spacing: 12) {
                        Mark(size: 44)
                        Text("Melody").font(.title2.weight(.bold)).fontDesign(.rounded)
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        Text("连接工作空间").font(.largeTitle.bold())
                        Text(viaRelay ? "用中继地址和可信设备提供的配对信息接入。配对后优先直连。" : "使用可达的协调端地址。请从可信终端或管理端获取配对信息。")
                            .foregroundStyle(.secondary).font(.subheadline).fixedSize(horizontal: false, vertical: true)
                    }
                    VStack(spacing: 14) {
                        Picker("配对入口", selection: $viaRelay) {
                            Text("中继").tag(true)
                            Text("直连").tag(false)
                        }
                        .pickerStyle(.segmented)
                        .disabled(store.busy)
                        entry(viaRelay ? "中继地址" : "协调端地址") {
                            TextField(viaRelay ? "https://…" : "https://…:7443", text: $address)
                                #if os(iOS)
                                .keyboardType(.URL).textContentType(.URL).submitLabel(.next)
                                #endif
                                .focused($focus, equals: .address)
                                .onSubmit { focus = .pin }
                                .accessibilityIdentifier("server")
                        }
                        Divider()
                        entry("协调端指纹") {
                            TextField("从可信终端获取的 8 组字符", text: $pin, axis: .vertical)
                                .font(.subheadline.monospaced()).lineLimit(1...3)
                                #if os(iOS)
                                .textInputAutocapitalization(.characters)
                                #endif
                                .focused($focus, equals: .pin).accessibilityIdentifier("pin")
                        }
                        Divider()
                        entry("一次性配对码") {
                            SecureField("10 位数字", text: $code)
                                #if os(iOS)
                                .keyboardType(.numberPad).textContentType(.oneTimeCode)
                                #endif
                                .focused($focus, equals: .code).accessibilityIdentifier("code")
                                .onChange(of: code) { _, value in
                                    code = String(value.filter { $0.isASCII && $0.isNumber }.prefix(10))
                                }
                        }
                        Divider()
                        entry("设备别名") {
                            TextField("用于辨认这台设备", text: $name)
                                .focused($focus, equals: .name)
                        }
                    }
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    #else
                    .textFieldStyle(.roundedBorder)
                    .controlSize(.large)
                    #endif
                    .autocorrectionDisabled()
                    .padding(18).background(Color.paper, in: RoundedRectangle(cornerRadius: 20))
                    VStack(spacing: 14) {
                        Button {
                            focus = nil
                            var server = address.trimmed
                            if !server.contains("://") { server = "https://" + server }
                            let payload: Fields = ["server": server, "pin": pin, "code": code, "name": name.trimmed, "remote": viaRelay]
                            Task { await store.pair(payload) }
                        } label: {
                            HStack {
                                if store.busy { ProgressView().tint(.melodyInk) }
                                Text(store.busy ? "正在核验身份…" : "核验并配对").fontWeight(.semibold)
                            }.frame(maxWidth: .infinity)
                        }
                        #if os(macOS)
                        .keyboardShortcut(.defaultAction)
                        #endif
                        .accessibilityIdentifier("pair")
                        .melodyPrimary().controlSize(.large)
                        .disabled(store.busy || address.trimmed.isEmpty || code.count != 10 || !validPin || name.trimmed.isEmpty)
                        Label("指纹与连接核验通过后才会发送配对码。", systemImage: "lock.shield")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                }
                .frame(maxWidth: 540, alignment: .leading).padding(22)
            }
            .background(Color.canvas)
            #if os(iOS)
            .scrollDismissesKeyboard(.interactively)
            .toolbar {
                ToolbarItemGroup(placement: .keyboard) {
                    Spacer()
                    Button("完成") { focus = nil }
                }
            }
            #endif
        }
        .privacySensitive()
        #if os(iOS)
        .onChange(of: phase) { _, next in
            if next == .background { focus = nil }
        }
        #endif
        #if MELODY_TEST && targetEnvironment(simulator)
        .onAppear {
            guard ProcessInfo.processInfo.arguments.contains("--fixture"),
                  let file = Bundle.main.url(forResource: "Synthetic", withExtension: "json"),
                  let data = try? Data(contentsOf: file),
                  let fields = try? JSONDecoder().decode([String: String].self, from: data) else { return }
            address = fields["server"] ?? ""
            pin = fields["pin"] ?? ""
            code = fields["code"] ?? ""
            name = fields["name"] ?? ""
        }
        #endif
    }

    private var validPin: Bool {
        let value = pin.filter { !$0.isWhitespace && $0 != "-" }
        return value.count == 32 && value.allSatisfy(\.isHexDigit)
    }

    private func entry(_ title: String, @ViewBuilder field: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.subheadline.weight(.medium))
            field().frame(maxWidth: .infinity, alignment: .leading).accessibilityLabel(title)
        }
    }
}

struct Waiting: View {
    @Environment(Store.self) private var store
    var body: some View {
        VStack(spacing: 20) {
            Mark(size: 64)
            Text("等待管理端确认").font(.title.bold())
            Text("请在已配对的管理端核对这台设备的指纹。")
                .multilineTextAlignment(.center).foregroundStyle(.secondary)
            Text(store.waiting).font(.title2.monospaced().bold()).privacySensitive()
            ProgressView()
            if !store.connection.isEmpty { NetworkNotice() }
            Button("取消配对", role: .destructive) { Task { await store.leave() } }
            if !store.online && !store.connection.isEmpty { ForgetButton() }
        }.padding(24)
    }
}
