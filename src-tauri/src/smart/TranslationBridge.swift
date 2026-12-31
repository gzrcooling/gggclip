// The model picker and native translation panel share language preferences.
// The AppKit bridge is called on the window's main thread by Tauri.
import AppKit
import NaturalLanguage
import SwiftUI
import Translation

private func gggTranslationText(_ zh: String, _ en: String) -> String {
    Locale.preferredLanguages.first?.hasPrefix("zh") == true ? zh : en
}

@_cdecl("ggg_translation_language")
public func gggTranslationLanguage(_ bytes: UnsafePointer<UInt8>, _ count: Int,
                                   _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int {
    let text = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    let recognizer = NLLanguageRecognizer()
    recognizer.processString(String(text.prefix(4096)))
    let language = recognizer.languageHypotheses(withMaximum: 1).first
    let code = (language?.value ?? 0) >= 0.30 ? language?.key.rawValue ?? "" : ""
    let data = Array(code.utf8)
    guard data.count <= capacity else { return 0 }
    for (i, byte) in data.enumerated() { result[i] = byte }
    return data.count
}

public typealias GGGTranslationCopy = @convention(c) (UnsafePointer<UInt8>?, Int) -> Void

@MainActor
private final class GGGTranslationPresenter: NSObject, NSPopoverDelegate {
    static let shared = GGGTranslationPresenter()
    var popover: NSPopover?
    weak var legacy: NSView?

    func popoverDidClose(_ notification: Notification) {
        if notification.object as? NSPopover === popover {
            popover = nil
        }
    }
}

@MainActor
@_cdecl("ggg_translation_show")
public func gggTranslationShow(_ handle: UnsafeRawPointer, _ bytes: UnsafePointer<UInt8>, _ count: Int,
                               _ x: Double, _ y: Double, _ width: Double, _ height: Double,
                               _ copy: @escaping GGGTranslationCopy) -> Bool {
    let window = Unmanaged<NSWindow>.fromOpaque(handle).takeUnretainedValue()
    guard let content = window.contentView, window.isVisible else { return false }
    let text = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    let anchor = NSRect(x: x, y: content.isFlipped ? y : content.bounds.height - y - height,
                        width: width, height: height)
    let presenter = GGGTranslationPresenter.shared
    presenter.popover?.close()
    presenter.legacy?.removeFromSuperview()
    if #available(macOS 15, *) {
        let popover = NSPopover()
        let panel = GGGTranslationPanel(text: text) { translation in
            Array(translation.utf8).withUnsafeBufferPointer { copy($0.baseAddress, $0.count) }
        }
        popover.contentViewController = NSHostingController(rootView: panel)
        popover.behavior = .transient
        popover.delegate = presenter
        presenter.popover = popover
        popover.show(relativeTo: anchor, of: content, preferredEdge: .maxY)
        return true
    } else if #available(macOS 14.4, *) {
        let host = NSHostingView(rootView: GGGTranslationLegacy(text: text))
        host.frame = anchor
        content.addSubview(host)
        presenter.legacy = host
        return true
    }
    return false
}

@available(macOS 14.4, *)
private struct GGGTranslationLegacy: View {
    let text: String
    @State private var visible = false

    var body: some View {
        Color.clear
            .translationPresentation(isPresented: $visible, text: text)
            .onAppear { visible = true }
            .onChange(of: visible) { _, presented in
                if !presented { GGGTranslationPresenter.shared.legacy?.removeFromSuperview() }
            }
    }
}

@available(macOS 15, *)
private enum GGGTranslationLanguages {
    static func source(for text: String, supported: [Locale.Language], remembered: String) -> Locale.Language? {
        let sample = String(text.prefix(4096))
        let letters = sample.unicodeScalars.filter { CharacterSet.letters.contains($0) }
        guard !letters.isEmpty else { return nil }

        let recognizer = NLLanguageRecognizer()
        recognizer.processString(sample)
        let hypothesis = recognizer.languageHypotheses(withMaximum: 1).first
        if let (language, confidence) = hypothesis, confidence >= 0.30 {
            return match(language.rawValue, in: supported)
        }

        if let previous = match(remembered, in: supported) { return previous }
        if letters.allSatisfy(\.isASCII), let english = match("en", in: supported) { return english }
        return hypothesis.flatMap { match($0.key.rawValue, in: supported) }
    }

    static func target(for source: Locale.Language?, supported: [Locale.Language],
                              remembered: String, preferred: [String]) -> Locale.Language? {
        let choices = supported.filter { $0.languageCode != source?.languageCode }
        for identifier in [remembered] + preferred + ["en", "zh-Hans"] {
            if let language = match(identifier, in: choices) { return language }
        }
        return choices.first
    }

    private static func match(_ identifier: String, in supported: [Locale.Language]) -> Locale.Language? {
        let requested = Locale.Language(identifier: identifier)
        guard !identifier.isEmpty, let code = requested.languageCode else { return nil }
        return supported.first { $0.minimalIdentifier == requested.minimalIdentifier }
            ?? supported.first { $0.languageCode == code && $0.script == requested.script }
            ?? supported.first { $0.languageCode == code }
    }
}

@available(macOS 15, *)
private struct GGGTranslationPanel: View {
    let text: String
    let copyText: (String) -> Void

    @AppStorage("translationSourceFallback") private var sourceFallback = ""
    @AppStorage("translationTargetLanguage") private var targetPreference = ""
    @State private var languages: [Locale.Language] = []
    @State private var source: Locale.Language?
    @State private var target: Locale.Language?
    @State private var configuration: TranslationSession.Configuration?
    @State private var state: TranslationState = .preparing

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !languages.isEmpty {
                HStack(spacing: 12) {
                    languagePicker(gggTranslationText("原文", "From"), languages: languages,
                                   selection: Binding(get: { source?.minimalIdentifier ?? "" },
                                                      set: { selectSource($0) }))
                    languagePicker(gggTranslationText("译为", "To"), languages: languages.filter { $0.languageCode != source?.languageCode },
                                   selection: Binding(get: { target?.minimalIdentifier ?? "" },
                                                      set: { selectTarget($0) }))
                }
                Divider()
            }
            result
        }
        .padding(14)
        .frame(width: 350, alignment: .leading)
        .task { await prepare() }
        .translationTask(configuration, action: Self.translate(text) { [configuration] result in
            if configuration == self.configuration { state = result }
        })
    }

    private func languagePicker(_ title: String, languages: [Locale.Language],
                                selection: Binding<String>) -> some View {
        Picker(title, selection: selection) {
            if selection.wrappedValue.isEmpty {
                Text(gggTranslationText("选择语言", "Select Language")).tag("")
            }
            ForEach(languages, id: \.minimalIdentifier) { language in
                Text(verbatim: languageName(language)).tag(language.minimalIdentifier)
            }
        }
        .pickerStyle(.menu)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private var result: some View {
        switch state {
        case .preparing, .translating:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(configuration == nil ? gggTranslationText("正在识别语言…", "Detecting Language…") : gggTranslationText("正在翻译…", "Translating…"))
                    .foregroundStyle(.secondary)
            }
        case .needsSource:
            Text(gggTranslationText("请在上方选择原文语言。", "Choose the source language above."))
                .foregroundStyle(.secondary)
        case .failed(let message):
            Text(verbatim: message).foregroundStyle(.secondary)
            Button(gggTranslationText("重试", "Retry")) {
                if languages.isEmpty {
                    Task { await prepare() }
                } else {
                    startTranslation()
                }
            }
        case .translated(let translation):
            GGGTranslationResult(translation: translation, copyText: copyText)
        }
    }

    private func prepare() async {
        state = .preparing
        let available = await Self.systemLanguages()
        guard !Task.isCancelled else { return }
        guard !available.isEmpty else {
            state = .failed(gggTranslationText("暂时无法加载系统翻译语言。", "System translation languages are unavailable."))
            return
        }
        languages = available.sorted { languageName($0).localizedStandardCompare(languageName($1)) == .orderedAscending }
        source = GGGTranslationLanguages.source(for: text, supported: languages, remembered: sourceFallback)
        target = defaultTarget
        startTranslation()
    }

    nonisolated private static func systemLanguages() async -> [Locale.Language] {
        await LanguageAvailability().supportedLanguages
    }

    nonisolated private static func translate(_ text: String, deliver: @escaping @MainActor (TranslationState) -> Void)
        -> (TranslationSession) async -> Void {
        { session in
            guard !Task.isCancelled else { return }
            let result: TranslationState
            do {
                let response = try await session.translate(text)
                result = .translated(response.targetText)
            } catch TranslationError.unsupportedLanguagePairing {
                result = .failed(gggTranslationText("系统不支持这个语言组合。", "The system does not support this language pair."))
            } catch {
                result = .failed(error.localizedDescription)
            }
            if !Task.isCancelled { await deliver(result) }
        }
    }

    private var defaultTarget: Locale.Language? {
        GGGTranslationLanguages.target(for: source, supported: languages, remembered: targetPreference,
                                    preferred: Locale.preferredLanguages)
    }

    private func selectSource(_ identifier: String) {
        guard let language = languages.first(where: { $0.minimalIdentifier == identifier }) else { return }
        source = language
        sourceFallback = language.minimalIdentifier
        if target == nil || target?.languageCode == language.languageCode {
            target = defaultTarget
        }
        startTranslation()
    }

    private func selectTarget(_ identifier: String) {
        guard let language = languages.first(where: { $0.minimalIdentifier == identifier }) else { return }
        target = language
        targetPreference = language.minimalIdentifier
        startTranslation()
    }

    private func startTranslation() {
        guard let source, let target else {
            configuration = nil
            state = .needsSource
            return
        }
        state = .translating
        if configuration?.source == source, configuration?.target == target {
            configuration?.invalidate()
        } else {
            configuration = TranslationSession.Configuration(source: source, target: target)
        }
    }

    private func languageName(_ language: Locale.Language) -> String {
        Locale.current.localizedString(forIdentifier: language.minimalIdentifier) ?? language.minimalIdentifier
    }

    private enum TranslationState: Sendable {
        case preparing, translating, needsSource, failed(String), translated(String)
    }
}

@available(macOS 15, *)
private struct GGGTranslationResult: View {
    let translation: String
    let copyText: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ScrollView {
                Text(verbatim: translation)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 200)
            .fixedSize(horizontal: false, vertical: true)
            Button(gggTranslationText("复制译文", "Copy Translation")) { copyText(translation) }
        }
    }
}
