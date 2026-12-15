import Foundation
import Security

/// The Cloudflare API token lives in one file, `~/.config/tunnelbar/token`, readable by the
/// current user only. It is never in the config file and never in the core. Reading a file asks
/// for no password, unlike the Keychain, which asked at every read of an app signed ad hoc.
enum TokenStore {
    private static let lock = NSLock()
    /// The token as read once from the file. `nil` = not read yet.
    nonisolated(unsafe) private static var cache: String??

    /// `~/.config/tunnelbar/token`.
    private static var file: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".config", isDirectory: true)
            .appendingPathComponent("tunnelbar", isDirectory: true)
            .appendingPathComponent("token")
    }

    /// Whether a token is stored.
    static func exists() -> Bool {
        read() != nil
    }

    static func read() -> String? {
        lock.lock()
        defer { lock.unlock() }
        if let cached = cache { return cached }
        var token = (try? String(contentsOf: file, encoding: .utf8))?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        if token?.isEmpty ?? true { token = nil }
        if token == nil { token = migrateFromKeychain() }
        cache = .some(token)
        return token
    }

    /// Replaces any existing token.
    @discardableResult
    static func save(_ token: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard write(token) else { return false }
        cache = .some(token)
        return true
    }

    static func delete() {
        lock.lock()
        defer { lock.unlock() }
        try? FileManager.default.removeItem(at: file)
        LegacyKeychain.delete()
        cache = .some(nil)
    }

    /// Writes the file with mode 0600 from the start. The folder is created with mode 0700 when
    /// it does not exist yet; an existing `~/.config` is left as it is.
    private static func write(_ token: String) -> Bool {
        let manager = FileManager.default
        let directory = file.deletingLastPathComponent()
        do {
            try manager.createDirectory(at: directory, withIntermediateDirectories: true)
            try manager.setAttributes([.posixPermissions: 0o700], ofItemAtPath: directory.path)
            let temporary = directory.appendingPathComponent("token.tmp")
            try? manager.removeItem(at: temporary)
            guard manager.createFile(
                atPath: temporary.path, contents: Data(token.utf8),
                attributes: [.posixPermissions: 0o600])
            else { return false }
            _ = try manager.replaceItemAt(file, withItemAt: temporary)
            try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
            return true
        } catch {
            return false
        }
    }

    /// A token saved by an earlier version is moved to the file once. This is the last read of
    /// the Keychain, so it can ask for the password one last time.
    private static func migrateFromKeychain() -> String? {
        guard let token = LegacyKeychain.read(), !token.isEmpty, write(token) else { return nil }
        LegacyKeychain.delete()
        return token
    }
}

/// The Keychain item that earlier versions used. Only read once to move it, then deleted.
private enum LegacyKeychain {
    private static var query: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "fr.kubeli-lab.tunnelbar",
            kSecAttrAccount as String: "cloudflare-api-token",
        ]
    }

    static func read() -> String? {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: AnyObject?
        guard SecItemCopyMatching(request as CFDictionary, &result) == errSecSuccess,
            let data = result as? Data
        else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func delete() {
        SecItemDelete(query as CFDictionary)
    }
}
