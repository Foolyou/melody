import SwiftUI

struct WorkingDirectory: View {
    let path: String

    var body: some View {
        Label {
            Text(verbatim: path == "." ? "项目根目录" : path).textSelection(.enabled)
        } icon: {
            Image(systemName: "folder")
        }
        .font(.footnote).foregroundStyle(.secondary)
    }
}

struct DecisionCard: View {
    @Environment(Store.self) private var store
    let item: Decision
    let job: Work
    let space: Workspace
    @State private var answers: [String: String] = [:]
    @State private var confirm = false
    private var input: Bool { item.kind == "input" }
    private var approval: String { input ? "提交回答" : item.kind == "dispatch" ? "确认计划" : "批准本次" }
    private var complete: Bool {
        !input || item.questions?.allSatisfy {
            guard let value = answers[$0.id] else { return false }
            return !value.trimmed.isEmpty && value.utf16.count <= 4000
        } == true
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            Label(item.title, systemImage: input ? "text.bubble" : "hand.raised")
                .foregroundStyle(Color.amber).font(.headline)
            Text([space.machine(job.node)?.name ?? "执行设备", job.project].joined(separator: " · "))
                .font(.subheadline).foregroundStyle(.secondary)
            if let reason = item.reason, !reason.isEmpty { Text(verbatim: reason).font(.subheadline) }
            if !item.detail.isEmpty {
                Text(verbatim: item.detail).font(.subheadline.monospaced())
                    .textSelection(.enabled).lineSpacing(3).frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12).background(Color.canvas, in: RoundedRectangle(cornerRadius: 12))
            }
            if let folder = item.folder { WorkingDirectory(path: folder) }
            if let steps = job.plan {
                ForEach(steps) { step in
                    VStack(alignment: .leading, spacing: 5) {
                        Text(step.key + " · " + space.assignment(step)).font(.subheadline.weight(.medium))
                        Text(step.goal)
                        if !step.requires.isEmpty { Text("所需能力  " + step.requires.joined(separator: "、")).font(.footnote) }
                        if !step.after.isEmpty { Text("依赖  " + step.after.joined(separator: "、")).font(.footnote) }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                    Divider()
                }
            }
            ForEach(item.questions ?? []) { question in
                Text(question.label).font(.subheadline.weight(.semibold))
                ForEach(Array(question.options.enumerated()), id: \.offset) { _, option in
                    Button { answers[question.id] = option } label: {
                        Label(option, systemImage: answers[question.id] == option ? "checkmark.circle.fill" : "circle")
                    }
                }
                TextField("输入回答", text: Binding(get: { answers[question.id] ?? "" },
                                                set: { answers[question.id] = $0 }), axis: .vertical)
                    .textFieldStyle(.roundedBorder)
            }
            HStack(spacing: 10) {
                if !input {
                    Button("拒绝", role: .destructive) { submit(false) }
                        .buttonStyle(.bordered).tint(.red).accessibilityIdentifier("reject")
                }
                Spacer()
                Button(approval) {
                    if input { submit(true) } else { confirm = true }
                }
                .buttonStyle(.borderedProminent).disabled(!complete)
                .accessibilityIdentifier("approve")
            }.controlSize(.large)
        }
        .disabled(!store.canAct)
        .padding(16).background(Color.paper, in: RoundedRectangle(cornerRadius: 18))
        .overlay(RoundedRectangle(cornerRadius: 18).stroke(Color.amber.opacity(0.3)))
        .confirmationDialog(approval + "？", isPresented: $confirm, titleVisibility: .visible) {
            Button("确认执行") { submit(true) }.accessibilityIdentifier("confirm-operation")
            Button("取消", role: .cancel) {}
        } message: {
            Text((space.machine(job.node)?.name ?? job.project) + " · " + item.title)
        }
    }

    private func submit(_ accept: Bool) {
        guard let current = store.board?.focus, current.ask == item, current.current == job.id,
              store.board?.space.task(job.id)?.plan == job.plan else {
            store.error = "请求已变化，请重新核对。"
            return
        }
        var action: Fields = ["type": "answer", "run": job.id, "requestId": item.id, "accept": accept]
        if input { action["answers"] = answers.mapValues(\.trimmed) }
        Task { await store.perform(action) }
    }
}

struct WorkDetails: View {
    @Environment(Store.self) private var store
    let run: Work
    let session: Session
    let space: Workspace
    private var canRetry: Bool {
        !session.closed && session.bot == run.bot && (session.current == run.id ||
            run.mode == "check" && !run.phase.active && !session.phase.active)
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(run.mode == "check" ? "版本检查" : "执行记录").font(.headline)
                Spacer()
                PhaseText(phase: run.phase).font(.caption)
            }
            if let version = run.version { Text(verbatim: version).font(.caption.monospaced()).textSelection(.enabled) }
            if let result = run.result { receipt(result) }
            ForEach(run.children, id: \.self) { id in
                if let child = space.task(id) {
                    Divider()
                    Button {
                        store.open(child.session)
                    } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(child.step?.goal ?? child.goal).multilineTextAlignment(.leading)
                                Text(space.machine(child.node)?.name ?? child.project).font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            PhaseText(phase: child.phase).font(.caption)
                            Image(systemName: "chevron.right").font(.caption)
                        }
                    }.disabled(space.session(child.session) == nil)
                    if let reason = child.reason, !reason.isEmpty { Text(reason).font(.footnote) }
                    if let result = child.result { receipt(result) }
                    if canRetry && child.phase == .blocked && child.delivery == "cancelled" {
                        Button("补做此项", systemImage: "arrow.clockwise") {
                            Task { await store.perform(["type": "retry", "run": child.id]) }
                        }.disabled(!store.canAct)
                    }
                }
            }
        }.padding(15).frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.paper, in: RoundedRectangle(cornerRadius: 16))
    }
    private func receipt(_ result: Work.Result) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            Text("已检查 \(result.checked) 项，共 \(result.files) 个文件").font(.footnote)
            Text(verbatim: result.digest).font(.caption.monospaced()).textSelection(.enabled)
        }.foregroundStyle(.secondary)
    }
}
