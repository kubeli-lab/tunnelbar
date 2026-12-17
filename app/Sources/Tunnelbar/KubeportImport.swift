import Foundation

/// What an import of a Kubeport configuration says to the user, in words.
extension ImportReportView {
    /// What an import on demand did, one line per fact. Counts only: the names are in the list.
    var summary: String {
        guard found else { return L("import.noFile", (path as NSString).abbreviatingWithTildeInPath) }
        var lines: [String] = []
        if !added.isEmpty { lines.append(L("import.added", String(added.count))) }
        if !alreadyPresent.isEmpty { lines.append(L("import.already", String(alreadyPresent.count))) }
        if !invalid.isEmpty { lines.append(L("import.invalid", invalidList)) }
        if lines.isEmpty { lines.append(L("import.empty")) }
        if let note = kubeconfigNote { lines.append(note) }
        return lines.joined(separator: "\n")
    }

    /// What the first launch shows: nothing when no Forward came in and none was refused.
    var launchNotice: String? {
        var parts: [String] = []
        switch added.count {
        case 0: break
        case 1: parts.append(L("message.importedOne"))
        default: parts.append(L("message.importedMany", String(added.count)))
        }
        if !invalid.isEmpty { parts.append(L("message.importInvalid", invalid.map(\.name).joined(separator: ", "))) }
        if !added.isEmpty, let note = kubeconfigNote { parts.append(note) }
        return parts.isEmpty ? nil : parts.joined(separator: "\n")
    }

    /// `name (reason)` for each entry left out.
    private var invalidList: String {
        invalid.map { "\($0.name) (\($0.reason))" }.joined(separator: ", ")
    }

    /// The file names a kubeconfig of its own: TunnelBar reads the login shell's.
    private var kubeconfigNote: String? {
        kubeconfig.map { L("import.kubeconfig", ($0 as NSString).abbreviatingWithTildeInPath) }
    }
}
