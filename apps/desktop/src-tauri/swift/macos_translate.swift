import Foundation
import Translation

private struct InputItem: Decodable {
    let id: String
    let text: String
}

private struct InputPayload: Decodable {
    let source: String
    let target: String
    let items: [InputItem]
}

private struct OutputItem: Encodable {
    let id: String
    let text: String
}

private struct OutputPayload: Encodable {
    let ok: Bool
    let code: String?
    let message: String?
    let items: [OutputItem]
}

private func encodeOutput(_ payload: OutputPayload) -> UnsafeMutablePointer<CChar>? {
    guard let data = try? JSONEncoder().encode(payload),
          let text = String(data: data, encoding: .utf8)
    else {
        return nil
    }
    return strdup(text)
}

private final class Box<T>: @unchecked Sendable {
    var value: T
    init(_ value: T) { self.value = value }
}

@_cdecl("traday_macos_string_free")
public func traday_macos_string_free(_ ptr: UnsafeMutablePointer<CChar>?) {
    if let ptr {
        free(ptr)
    }
}

@_cdecl("traday_macos_translate_batch")
public func traday_macos_translate_batch(
    _ inputJsonPtr: UnsafePointer<CChar>?
) -> UnsafeMutablePointer<CChar>? {
    guard let inputJsonPtr else {
        return encodeOutput(OutputPayload(ok: false, code: "invalid_input", message: "missing input", items: []))
    }
    let raw = String(cString: inputJsonPtr)
    guard let data = raw.data(using: .utf8),
          let input = try? JSONDecoder().decode(InputPayload.self, from: data)
    else {
        return encodeOutput(OutputPayload(ok: false, code: "invalid_input", message: "invalid json", items: []))
    }
    if input.items.isEmpty {
        return encodeOutput(OutputPayload(ok: true, code: nil, message: nil, items: []))
    }

    #if compiler(>=6.2)
    if #available(macOS 26.0, *) {
        let sem = DispatchSemaphore(value: 0)
        let resultBox = Box(
            OutputPayload(ok: false, code: "failed", message: "translation did not complete", items: [])
        )
        Task.detached(priority: .userInitiated) {
            let availability = LanguageAvailability()
            // Warm up supportedLanguages so translationd reports installed packs accurately on cold start.
            _ = await availability.supportedLanguages
            let src = Locale.Language(identifier: input.source)
            let dst = Locale.Language(identifier: input.target)
            let status = await availability.status(from: src, to: dst)
            switch status {
            case .installed:
                let session = TranslationSession(installedSource: src, target: dst)
                let reqs = input.items.map {
                    TranslationSession.Request(sourceText: $0.text, clientIdentifier: $0.id)
                }
                do {
                    let responses = try await session.translations(from: reqs)
                    var out: [OutputItem] = []
                    out.reserveCapacity(responses.count)
                    for (idx, resp) in responses.enumerated() {
                        let itemId = resp.clientIdentifier ?? (idx < input.items.count ? input.items[idx].id : String(idx))
                        out.append(OutputItem(id: itemId, text: resp.targetText))
                    }
                    resultBox.value = OutputPayload(ok: true, code: nil, message: nil, items: out)
                } catch {
                    resultBox.value = OutputPayload(
                        ok: false,
                        code: "failed",
                        message: error.localizedDescription,
                        items: []
                    )
                }
            case .supported:
                resultBox.value = OutputPayload(
                    ok: false,
                    code: "pack_not_installed",
                    message: "language pack not installed",
                    items: []
                )
            case .unsupported:
                resultBox.value = OutputPayload(
                    ok: false,
                    code: "unsupported_pair",
                    message: "unsupported language pair",
                    items: []
                )
            @unknown default:
                resultBox.value = OutputPayload(
                    ok: false,
                    code: "failed",
                    message: "unknown availability status",
                    items: []
                )
            }
            sem.signal()
        }
        if Thread.isMainThread {
            let deadline = Date(timeIntervalSinceNow: 30)
            while sem.wait(timeout: .now()) == .timedOut {
                if Date() >= deadline {
                    return encodeOutput(
                        OutputPayload(ok: false, code: "timeout", message: "translation timed out", items: [])
                    )
                }
                RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02))
            }
            return encodeOutput(resultBox.value)
        }
        let waitResult = sem.wait(timeout: .now() + .seconds(30))
        if waitResult == .timedOut {
            return encodeOutput(OutputPayload(ok: false, code: "timeout", message: "translation timed out", items: []))
        }
        return encodeOutput(resultBox.value)
    }
    #endif

    return encodeOutput(
        OutputPayload(
            ok: false,
            code: "unsupported_os",
            message: "requires macOS 26 or later",
            items: []
        )
    )
}
