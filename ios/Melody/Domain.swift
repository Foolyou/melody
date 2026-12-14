import Foundation

typealias Fields = [String: Any]

struct Account: Decodable, Identifiable {
    let id, name, space: String
    let owner: Bool
    let pending: Bool?
    let fingerprint: String?
}

struct Choice: Decodable, Identifiable {
    let id, name: String
}

struct Snapshot: Decodable {
    struct Security: Decodable {
        let pin, relay: String
        let relayPin: String?
    }
    let security: Security
    let revision: String
    let me: Account
    let clients: [Account]
    let spaces: [Choice]
    let space: Workspace
    let focus: Session?
}

struct Workspace: Decodable, Identifiable {
    let id, name, mainBot: String
    let strict: Bool
    let bots: [Bot]
    let machines: [Machine]
    let sessions: [Session]
    let work: [Work]

    var nodes: [Machine] { machines.filter { $0.approved && !$0.revoked } }
    var activeBots: [Bot] { bots.filter { $0.recovered != true } }
    var ordered: [Session] { sessions.sorted { $0.updated > $1.updated } }
    var pending: [Session] { ordered.filter { $0.ask != nil || $0.phase == .unknown } }
    func bot(_ id: String) -> Bot? { bots.first { $0.id == id } }
    func machine(_ id: String) -> Machine? { machines.first { $0.id == id } }
    func session(_ id: String) -> Session? { sessions.first { $0.id == id } }
    func task(_ id: String?) -> Work? { work.first { $0.id == id } }
    func project(_ session: Session) -> String {
        bot(session.bot)?.name ?? session.project
    }
    func assignment(_ step: Step) -> String {
        let agent = bot(step.bot)?.name ?? "独立会话"
        let host = machine(step.node)?.name ?? "自动选择设备"
        return agent + " · " + host
    }
}

struct Machine: Decodable, Identifiable {
    struct Info: Decodable, Equatable {
        let os, version, runtime, profile: String
        let tools, projects, features, available: [String]
        let native, write: Bool

        var status: String {
            switch runtime {
            case "ready": "Codex 已就绪"
            case "missing": "未安装 Codex"
            case "signedOut": "Codex 待登录"
            default: "Codex 状态未知"
            }
        }
    }
    let id, name: String
    let info: Info
    let fingerprint: String?
    let online, approved, revoked, allowModel, allowNative, busy: Bool
    let tags: [String]
    var state: String {
        if revoked { return "已撤销" }
        if !online { return "离线" }
        if !approved { return "待确认" }
        return busy ? "忙碌" : "在线"
    }
}

struct Bot: Decodable, Identifiable {
    let id, name, host, project, persona, memory, preferred: String
    let requires, nodes, partners: [String]
    let mainSession: String?
    let recovered: Bool?
}

enum Phase: String, Decodable {
    case idle, queued, delivered, running, input, approval, completed, failed, blocked, unknown, stopped
    var title: String {
        switch self {
        case .idle: "空闲"
        case .queued: "已暂存"
        case .delivered: "已送达"
        case .running: "执行中"
        case .input: "待输入"
        case .approval: "待审批"
        case .completed: "已完成"
        case .failed: "执行失败"
        case .blocked: "未执行"
        case .unknown: "待核对"
        case .stopped: "已中止"
        }
    }
    var active: Bool {
        switch self {
        case .delivered, .running, .queued, .approval, .input, .unknown: true
        default: false
        }
    }
}

struct Session: Decodable, Identifiable {
    let id, name, bot, node, project, info: String
    let preview, current, imported, parent: String?
    let closed: Bool
    let unread, recovered: Bool?
    let updated: Int64
    let phase: Phase
    let messages: [Message]?
    let ask: Decision?
    let desktop: [DesktopItem]?
    var status: String {
        if recovered == true { return "已恢复 · 只读" }
        if closed { return "已结束" }
        if imported != nil { return "桌面历史" }
        return phase.title
    }
}

struct DesktopItem: Decodable, Identifiable {
    let id, title: String
    let active: Bool
    let session: String?
}

struct Message: Decodable, Identifiable {
    struct Operation: Decodable {
        let command, folder, changes: String?
    }
    let id, text, role: String
    let time: Int64
    let source, run: String?
    let approval: Operation?
}

struct Decision: Decodable, Identifiable, Equatable {
    struct Question: Decodable, Identifiable, Equatable {
        let id, label: String
        let options: [String]
    }
    let id, kind, title, detail: String
    let reason, folder: String?
    let patch: Bool?
    let questions: [Question]?
}

struct Step: Decodable, Identifiable, Equatable {
    let key, goal, bot, node: String
    let requires, after: [String]
    var id: String { key }
}

struct Work: Decodable, Identifiable {
    struct Result: Decodable {
        let version, digest: String
        let files, checked: Int
    }
    let id, session, mode, node, bot, project, goal, delivery: String
    let phase: Phase
    let reason, parent, version: String?
    let children: [String]
    let step: Step?
    let plan: [Step]?
    let result: Result?
    let updated: Int64
    let confirmedResult: Int64?
    var delivered: String {
        switch delivery {
        case "received": "设备已接收"
        case "cancelled": "已取消送达"
        default: "等待送达"
        }
    }
}

extension String {
    var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
    var items: [String] {
        var used = Set<String>()
        return components(separatedBy: CharacterSet(charactersIn: ",，\n"))
            .map(\.trimmed).filter { !$0.isEmpty && used.insert($0).inserted }
    }
}

extension Int64 {
    var date: Date { Date(timeIntervalSince1970: Double(self) / 1000) }
}
