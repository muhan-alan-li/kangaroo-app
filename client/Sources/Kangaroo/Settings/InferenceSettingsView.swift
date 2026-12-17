import SwiftUI

struct InferenceSettingsView: View {
    @ObservedObject var model: AppModel
    @State private var draft = InferenceSettings()
    @State private var apiKey = ""
    @State private var initialized = false
    @State private var choosingModel = false
    @State private var manualModel = false
    private var palette = WorkspacePalette()

    var body: some View {
        Form {
            if model.connection == .connected, model.snapshot != nil, !model.inferenceAvailable {
                Section {
                    Label("Kangaroo helper update required", systemImage: "exclamationmark.circle")
                    Text(AppModel.inferenceUnavailableMessage).foregroundStyle(.secondary)
                }
            }
            Section("Connection") {
                Picker("Provider", selection: Binding(
                    get: { draft.provider },
                    set: changeProvider
                )) {
                    ForEach(InferenceProvider.allCases) { provider in
                        Text(provider.title).tag(provider)
                    }
                }
                if draft.provider == .custom {
                    TextField("API URL", text: connectionField(\.baseURL), prompt: Text("http://localhost:11434/v1"))
                        .help("Paste the API base URL or its full models or chat completions URL.")
                }
                SecureField("API Key", text: Binding(
                    get: { apiKey },
                    set: {
                        apiKey = $0
                        model.resetInferenceDraft()
                    }
                ), prompt: Text(keyPrompt))
                if draft.provider == .claude {
                    TextField("Workspace ID", text: connectionField(\.workspaceID), prompt: Text("Optional"))
                }

                HStack {
                    catalogStatus
                    Spacer()
                    Button(model.inferenceModels.isEmpty ? "Load Models" : "Refresh Models") {
                        manualModel = false
                        model.loadInferenceModels(draft, key: apiKey)
                    }
                    .disabled(!canLoad || model.catalogStatus == .saving)
                }
            }
            .disabled(!model.inferenceAvailable || model.providerSave == .saving)

            Section {
                if manualModel {
                    TextField("Model ID", text: $draft.model, prompt: Text("Enter a model ID"))
                } else {
                    LabeledContent("Model") {
                        Button(selectedModelTitle) { choosingModel = true }
                            .disabled(model.inferenceModels.isEmpty)
                            .help("Choose from the provider’s available models")
                    }
                }

                HStack {
                    if draft.provider == .custom {
                        Button(manualModel ? "Choose from List" : "Enter Model ID") {
                            manualModel.toggle()
                        }
                        .disabled(manualModel && model.inferenceModels.isEmpty)
                    }
                    Spacer()
                    Button("Test Connection") { model.checkInference(draft, key: apiKey) }
                        .disabled(!canLoad || draft.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || model.inferenceCheck == .saving)
                    Button("Save", action: save)
                        .buttonStyle(.borderedProminent)
                        .tint(palette.action)
                        .disabled(!canSave)
                }
            } header: {
                Text("Model")
            } footer: {
                saveStatus
                checkStatus
            }
            .disabled(!model.inferenceAvailable || model.providerSave == .saving)
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        .disabled(!initialized || model.connection != .connected)
        .onChange(of: draft) { _, _ in model.clearInferenceCheck() }
        .onChange(of: apiKey) { _, _ in model.clearInferenceCheck() }
        .onChange(of: model.snapshot != nil) { _, _ in initializeDraft() }
        .onChange(of: model.catalogStatus) { _, status in
            if status == .saved && model.inferenceModels.count == 1 {
                draft.model = model.inferenceModels[0].id
            }
        }
        .onChange(of: model.providerSave) { _, status in
            if status == .saved {
                apiKey = ""
                if let settings = model.snapshot?.inference { draft = settings }
            }
        }
        .onDisappear {
            apiKey = ""
            initialized = false
            draft = InferenceSettings()
            manualModel = false
            model.resetInferenceDraft()
        }
        .onAppear(perform: initializeDraft)
        .sheet(isPresented: $choosingModel) {
            InferenceModelPicker(models: model.inferenceModels, selection: $draft.model)
        }
    }

    private var savedConnectionMatches: Bool {
        guard let settings = model.snapshot?.inference, settings.provider == draft.provider else { return false }
        if draft.provider != .custom { return true }
        return settings.baseURL == draft.baseURL.trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
    }

    private var keyPrompt: String {
        if savedConnectionMatches { return "Leave blank to keep current credential" }
        return draft.provider == .custom ? "Optional" : "Enter API key"
    }

    private var canLoad: Bool {
        let hasKey = !apiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if draft.provider != .custom { return hasKey || savedConnectionMatches }
        return !draft.baseURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var canSave: Bool {
        guard canLoad, model.catalogStatus != .saving, model.providerSave != .saving,
              !draft.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              draft != model.snapshot?.inference || !apiKey.isEmpty else { return false }
        return manualModel || model.inferenceModels.contains { $0.id == draft.model }
    }

    private var selectedModelTitle: String {
        if let model = model.inferenceModels.first(where: { $0.id == draft.model }) { return model.name }
        return draft.model.isEmpty ? "Choose Model…" : draft.model
    }

    @ViewBuilder
    private var catalogStatus: some View {
        switch model.catalogStatus {
        case .idle:
            EmptyView()
        case .saving:
            ProgressView().controlSize(.small).accessibilityLabel("Loading models")
        case .saved:
            Text(model.inferenceModels.isEmpty ? "No models returned" : "\(model.inferenceModels.count) models available")
                .foregroundStyle(.secondary)
        case .failed(let message):
            Label(message, systemImage: "exclamationmark.circle")
                .foregroundStyle(.red)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder
    private var saveStatus: some View {
        switch model.providerSave {
        case .idle:
            if let saved = model.snapshot?.inference {
                Label("\(saved.provider.title) · \(saved.model)", systemImage: "checkmark.circle")
                    .accessibilityLabel("Active for briefs, \(saved.provider.title), \(saved.model)")
            } else if model.snapshot?.briefsEnabled == true {
                Text("Existing DeepSeek connection is active for briefs.")
            }
        case .saving:
            ProgressView("Saving connection…").controlSize(.small)
        case .saved:
            Label("Inference settings saved.", systemImage: "checkmark.circle")
        case .failed(let message):
            Label(message, systemImage: "exclamationmark.circle")
                .foregroundStyle(.red)
        }
    }

    @ViewBuilder
    private var checkStatus: some View {
        switch model.inferenceCheck {
        case .idle: EmptyView()
        case .saving: ProgressView("Testing generation…").controlSize(.small)
        case .saved: Label("Generation succeeded with this model.", systemImage: "checkmark.circle")
        case .failed(let message): Label(message, systemImage: "exclamationmark.circle").foregroundStyle(.red)
        }
    }

    private func initializeDraft() {
        guard model.snapshot != nil, !initialized else { return }
        if let settings = model.snapshot?.inference { draft = settings }
        initialized = true
    }

    private func connectionField(_ field: WritableKeyPath<InferenceSettings, String>) -> Binding<String> {
        Binding(get: { draft[keyPath: field] }, set: {
            draft[keyPath: field] = $0
            model.resetInferenceDraft()
        })
    }

    private func changeProvider(_ provider: InferenceProvider) {
        if model.snapshot?.inference?.provider == provider, let settings = model.snapshot?.inference {
            draft = settings
        } else {
            draft = InferenceSettings(provider: provider)
        }
        apiKey = ""
        manualModel = false
        model.resetInferenceDraft()
    }

    private func save() {
        guard canSave else { return }
        model.saveInference(draft, key: apiKey)
    }
}

private struct InferenceModelPicker: View {
    @Environment(\.dismiss) private var dismiss
    let models: [InferenceModel]
    @Binding var selection: String
    @State private var query = ""
    private var palette = WorkspacePalette()

    private var filteredModels: [InferenceModel] {
        guard !query.isEmpty else { return models }
        return models.filter {
            $0.name.localizedCaseInsensitiveContains(query) || $0.id.localizedCaseInsensitiveContains(query)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            WorkspaceTitle(title: "Choose a Model")
            TextField("Search Models", text: $query, prompt: Text("Search by name or ID"))
                .textFieldStyle(.roundedBorder)
                .accessibilityLabel("Search models")
            List(filteredModels) { model in
                Button {
                    selection = model.id
                    dismiss()
                } label: {
                    HStack {
                        VStack(alignment: .leading) {
                            Text(model.name)
                            if model.name != model.id {
                                Text(model.id).font(.system(.caption, design: .monospaced)).foregroundStyle(palette.muted)
                            }
                        }
                        Spacer()
                        if model.id == selection { Image(systemName: "checkmark") }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .overlay {
                if filteredModels.isEmpty { ContentUnavailableView.search(text: query) }
            }
            .modifier(WorkspacePanel())
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
            }
        }
        .padding()
        .frame(width: 480, height: 400)
        .background(palette.canvas)
    }
}
