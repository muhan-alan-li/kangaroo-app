import AppKit
import PDFKit
import SwiftUI
import UniformTypeIdentifiers

@MainActor
struct ProfileEditor: View {
    @ObservedObject var model: AppModel
    let onboarding: Bool
    let openSetup: (() -> Void)?
    @State private var draft: Draft
    @State private var baseline: Draft
    @State private var submitted: Draft?
    @State private var step: Step
    @State private var visited: Step
    @State private var profileTab: Step = .you
    @State private var choosingKind = false
    @State private var profileValidationRequest: UUID?
    @State private var issue: Issue?
    @State private var resumeIssue: String?
    @State private var cityQuery = ""
    @State private var cityHighlight: Int?
    @State private var editingCity = false
    @State private var showingResumePicker = false
    @State private var wizardScroll: ScrollViewProxy?
    @FocusState private var focus: Field?
    private var palette = WorkspacePalette()

    init(model: AppModel, onboarding: Bool, openSetup: (() -> Void)? = nil) {
        self.model = model
        self.onboarding = onboarding
        self.openSetup = openSetup
        let draft = Draft(model.snapshot?.profile ?? Profile())
        _draft = State(initialValue: draft)
        _baseline = State(initialValue: draft)
        let arguments = ProcessInfo.processInfo.arguments
        let start = arguments.firstIndex(of: "--setup-step").flatMap { index -> Step? in
            guard arguments.indices.contains(index + 1), let value = Int(arguments[index + 1]) else { return nil }
            return Step(rawValue: value)
        }
        _step = State(initialValue: start ?? .you)
        _visited = State(initialValue: start ?? .you)
    }

    var body: some View {
        Group {
            if onboarding {
                wizard
            } else {
                profile
            }
        }
        .fileImporter(
            isPresented: $showingResumePicker,
            allowedContentTypes: [.pdf, UTType(filenameExtension: "docx") ?? .data]
        ) { result in
            do {
                try readResume(result.get())
            } catch {
                resumeIssue = error.localizedDescription
                announce(error.localizedDescription)
            }
        }
        .onChange(of: model.snapshot?.profile) { _, profile in
            guard submitted == nil, draft == baseline, let profile else { return }
            let updated = Draft(profile)
            draft = updated
            baseline = updated
        }
        .onChange(of: draft) { _, _ in
            if let issue, check(issue.step)?.field != issue.field { self.issue = nil }
        }
        .onChange(of: model.profileSave) { _, result in
            switch result {
            case .saved:
                if var saved = submitted {
                    saved.profile = model.snapshot?.profile ?? saved.value
                    saved.resumeText = nil
                    baseline = saved
                    draft = saved
                }
                submitted = nil
            case .failed(let message):
                submitted = nil
                announce(message)
            case .idle, .saving:
                break
            }
        }
    }

    private var saving: Bool {
        if case .saving = model.profileSave { true } else { false }
    }

    private var wizard: some View {
        VStack(spacing: 16) {
            ProgressView(value: Double(step.rawValue + 1), total: Double(Step.allCases.count))
                .tint(palette.action)
                .accessibilityLabel("Setup progress")
                .accessibilityValue("Step \(step.rawValue + 1) of \(Step.allCases.count)")
            HStack(spacing: 8) {
                ForEach(Step.allCases) { item in
                    Group {
                        if item != step && item.rawValue <= visited.rawValue {
                            Button { move(to: item) } label: { stepMarker(item) }
                                .buttonStyle(.plain)
                        } else {
                            stepMarker(item)
                                .accessibilityAddTraits(item == step ? .isSelected : [])
                        }
                    }
                    .frame(maxWidth: .infinity)
                }
            }
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    ProfileStyleTitle(title: step.title)
                        .focusable()
                        .focusEffectDisabled()
                        .focused($focus, equals: .heading)
                    Spacer()
                    WorkspaceMark()
                }
                .frame(height: 24)
                .padding(.horizontal, 28)
                .padding(.vertical, 20)
                WorkspaceRule()
                ScrollViewReader { proxy in
                    ScrollView {
                        wizardFields
                            .id(Field.panel)
                            .padding(28)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .onAppear { wizardScroll = proxy }
                    .onChange(of: step) { _, _ in proxy.scrollTo(Field.panel, anchor: .top) }
                }
            }
            .frame(height: 350)
            .modifier(WorkspacePanel())
            HStack {
                Button("Back") {
                    if let previous = Step(rawValue: step.rawValue - 1) { move(to: previous) }
                }
                .disabled(step == .you || saving)
                Spacer()
                if step == .review { saveStatus }
                Button(step == .review ? "Finish" : "Next", action: advance)
                    .buttonStyle(.borderedProminent)
                    .tint(palette.action)
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(saving || ProfileCatalog.bundled == nil)
            }
        }
        .frame(maxWidth: 600)
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear { focus = .heading }
    }

    @ViewBuilder
    private var wizardFields: some View {
        if step == .review { review } else { fields(step) }
    }

    private func stepMarker(_ item: Step) -> some View {
        VStack(spacing: 4) {
            Text(item.rawValue + 1, format: .number)
                .font(WorkspaceType.metadata.weight(.semibold))
                .frame(width: 24, height: 24)
                .foregroundStyle(item == step ? palette.accent : palette.muted)
                .background(item == step ? palette.selection : palette.recessed, in: Circle())
            Text(item.title)
                .font(.caption.weight(item == step ? .semibold : .regular))
                .foregroundStyle(item == step ? .primary : .secondary)
                .lineLimit(1)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Step \(item.rawValue + 1), \(item.title)")
    }

    private var profile: some View {
        VStack(alignment: .leading, spacing: 16) {
            profileTabs.modifier(WorkspacePanel())
            HStack {
                if let openSetup {
                    Button("Walk through setup", action: openSetup)
                        .disabled(saving)
                }
                Spacer()
                saveStatus
                Button("Save", action: save)
                    .buttonStyle(.borderedProminent)
                    .tint(palette.action)
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(draft == baseline || saving || ProfileCatalog.bundled == nil)
            }
        }
        .padding(.horizontal, 24)
        .padding(.top, 16)
        .padding(.bottom, 16)
        .frame(maxWidth: 808)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private var profileTabs: some View {
        VStack(spacing: 0) {
            Picker("Profile section", selection: $profileTab) {
                ForEach(Step.formSteps) { item in
                    Text(item.title).tag(item)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .fixedSize()
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(palette.recessed)

            WorkspaceRule()

            profileFields(profileTab)
                .id(profileTab)
        }
    }

    private func profileFields(_ item: Step) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                fields(item)
                    .padding(28)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .task(id: profileValidationRequest) {
                guard let issue, issue.step == item,
                      profileValidationRequest != nil else { return }
                await Task.yield()
                guard !Task.isCancelled else { return }
                reveal(issue, in: proxy)
                profileValidationRequest = nil
            }
        }
    }

    @ViewBuilder
    private var saveStatus: some View {
        switch model.profileSave {
        case .saving:
            ProgressView().controlSize(.small).accessibilityLabel("Saving profile")
        case .idle, .saved:
            if !onboarding && draft != baseline {
                Text("Unsaved changes").foregroundStyle(.secondary)
            } else if case .saved = model.profileSave {
                Label("Saved", systemImage: "checkmark").foregroundStyle(.secondary)
            }
        case .failed(let message):
            Text(message).foregroundStyle(.red)
        }
    }

    private func fields(_ section: Step) -> some View {
        VStack(alignment: .leading, spacing: onboarding ? 18 : 20) {
            if ProfileCatalog.bundled == nil {
                Label("The role and city catalogs could not be loaded.", systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.red)
            }
            switch section {
            case .you: aboutYou
            case .roles: roles
            case .places: places
            case .pay: pay
            case .review: EmptyView()
            }
        }
        .textFieldStyle(.roundedBorder)
        .disabled(saving)
    }

    @ViewBuilder
    private var aboutYou: some View {
        field("Name", .name) {
            TextField("Name", text: $draft.profile.candidate.name)
                .accessibilityLabel("Name").focused($focus, equals: .name).onSubmit { focus = .site }
        }
        field("Personal site", .site, optional: true) {
            TextField("Personal site", text: $draft.site, prompt: Text(verbatim: onboarding ? "https://" : "https://example.com"))
                .accessibilityLabel("Personal site").disableAutocorrection(true)
                .focused($focus, equals: .site).onSubmit { focus = .linkedin }
        }
        field("LinkedIn", .linkedin, optional: true) {
            TextField("LinkedIn", text: $draft.linkedin, prompt: Text(verbatim: "https://linkedin.com/in/…"))
                .accessibilityLabel("LinkedIn").disableAutocorrection(true)
                .focused($focus, equals: .linkedin).onSubmit { if onboarding { advance() } }
        }
        if !onboarding { Divider() }
        field("Resume", .resume, optional: true) {
            if let name = draft.profile.candidate.resume_name {
                HStack(spacing: 8) {
                    Label(name, systemImage: "doc.text").lineLimit(1).help(name)
                    Button("Replace", action: chooseResume).accessibilityLabel("Replace resume")
                    Button("Remove", action: removeResume).accessibilityLabel("Remove resume")
                }
            } else {
                Button("Choose a PDF or DOCX", action: chooseResume)
            }
            if let resumeIssue { errorText(resumeIssue) }
        }
    }

    @ViewBuilder
    private var roles: some View {
        field("Kind of work", .kind) {
            if let kind = draft.kind, !choosingKind {
                HStack {
                    Text(ProfileCatalog.bundled?.roles.kinds.first { $0.key == kind }?.label ?? "Other — I’ll type titles")
                    Spacer()
                    Button("Change") { choosingKind = true }
                        .accessibilityLabel("Change kind of work")
                }
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 178), alignment: .leading)], alignment: .leading, spacing: 6) {
                    if let catalog = ProfileCatalog.bundled {
                        ForEach(catalog.roles.kinds) { kind in
                            CanvasTileChoice(title: kind.label, selected: draft.kind == kind.key) { chooseKind(kind.key) }
                                .help(kind.blurb)
                        }
                    }
                    CanvasTileChoice(title: "Other — I’ll type titles", selected: draft.kind == "other") { chooseKind("other") }
                }
                .focusable().focused($focus, equals: .kind)
                .accessibilityLabel("Kind of work")
            }
        }

        if let kind = draft.kind, kind != "other" {
            field("Areas", .areas) {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: onboarding ? 195 : 150), alignment: .leading)],
                          alignment: .leading, spacing: 8) {
                    if let catalog = ProfileCatalog.bundled {
                        ForEach(catalog.roles.families.filter { $0.kind == kind }) { area in
                            toggleChoice(area.label, membership($draft.profile.targets.families, area.key))
                        }
                    }
                }
                .focusable().focused($focus, equals: .areas)
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Areas")
            }
        }
        if draft.kind != nil {
            field("Exact job titles", .titles) {
                HStack {
                    TextField("Exact job titles", text: $draft.pendingTitle, prompt: Text("e.g. Research Assistant"))
                        .accessibilityLabel("Exact job titles").focused($focus, equals: .titles).onSubmit(addTitle)
                    Button("Add", action: addTitle).disabled(draft.pendingTitle.trimmed.isEmpty)
                }
                if !draft.profile.targets.titles.isEmpty {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 160), alignment: .leading)], alignment: .leading) {
                        ForEach(Array(draft.profile.targets.titles.enumerated()), id: \.offset) { index, title in
                            HStack {
                                Text(title).lineLimit(1).help(title)
                                Button {
                                    draft.profile.targets.titles.remove(at: index)
                                } label: {
                                    Image(systemName: "xmark.circle.fill")
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("Remove \(title)")
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(.quaternary, in: Capsule())
                        }
                    }
                }
            }
        }
        if !onboarding { Divider() }
        field("Levels", .levels) {
            choiceGroup {
                toggleChoice("Entry level", $draft.profile.targets.entry)
                toggleChoice("Mid level", $draft.profile.targets.mid)
                toggleChoice("Senior", $draft.profile.targets.senior)
                toggleChoice("Internships / co-op", $draft.profile.targets.internships)
            }
        }
        field("Ignore postings older than", .age) {
            CanvasAgePresets(age: $draft.age) { ageInput }
        }
    }

    private var ageInput: some View {
        TextField("Ignore postings older than", text: $draft.age, prompt: Text("7"))
            .accessibilityLabel("Maximum posting age in days")
            .frame(width: 70).focused($focus, equals: .age)
            .onSubmit { if onboarding { advance() } }
    }

    @ViewBuilder
    private var places: some View {
        let cityMatches = ProfileCatalog.bundled?.searchCities(cityQuery) ?? []
        let selectedCityLabel = onboarding ? draft.catalogCity?.label : draft.cityLabel
        field("Current city", .city) {
            if let selectedCityLabel, !editingCity {
                HStack {
                    Label(selectedCityLabel, systemImage: "mappin")
                    Button("Change") {
                        if onboarding {
                            draft.clearCity()
                            cityQuery = ""
                        } else {
                            editingCity = true
                        }
                        focus = .city
                    }
                    .accessibilityLabel("Change current city")
                    .focused($focus, equals: .city)
                }
            } else {
                HStack(spacing: 8) {
                    if !onboarding {
                        Image(systemName: "magnifyingglass")
                            .foregroundStyle(.secondary)
                            .accessibilityHidden(true)
                    }
                    TextField("Current city", text: $cityQuery, prompt: Text("Search by city name"))
                        .accessibilityLabel("Current city")
                        .disableAutocorrection(true)
                        .focused($focus, equals: .city)
                        .onChange(of: cityQuery) { _, _ in cityHighlight = nil }
                        .onKeyPress(.downArrow) {
                            guard !cityMatches.isEmpty else { return .ignored }
                            cityHighlight = min((cityHighlight ?? -1) + 1, cityMatches.count - 1)
                            return .handled
                        }
                        .onKeyPress(.upArrow) {
                            guard let cityHighlight else { return .ignored }
                            self.cityHighlight = cityHighlight > 0 ? cityHighlight - 1 : nil
                            return .handled
                        }
                        .onSubmit {
                            if let cityHighlight, cityMatches.indices.contains(cityHighlight) {
                                chooseCity(cityMatches[cityHighlight])
                            } else if cityMatches.count == 1, let match = cityMatches.first {
                                chooseCity(match)
                            } else if cityQuery.trimmed.isEmpty && onboarding {
                                advance()
                            }
                        }
                    if editingCity {
                        Button("Cancel", action: endCityEditing)
                        Button("Remove City") {
                            draft.clearCity()
                            endCityEditing()
                        }
                    }
                }
                if !cityQuery.trimmed.isEmpty {
                    if cityMatches.isEmpty {
                        errorText("No matching cities. Try the city name and province or state.")
                    } else {
                        VStack(alignment: .leading, spacing: 2) {
                            ForEach(Array(cityMatches.enumerated()), id: \.element.id) { index, city in
                                Button { chooseCity(city) } label: {
                                    Label(city.label, systemImage: "mappin")
                                        .labelStyle(.titleOnly)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .padding(.vertical, 5)
                                        .padding(.horizontal, 8)
                                        .background {
                                            if cityHighlight == index {
                                                RoundedRectangle(cornerRadius: 4)
                                                    .fill(Color.accentColor.opacity(0.18))
                                            }
                                        }
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                .accessibilityAddTraits(cityHighlight == index ? .isSelected : [])
                            }
                        }
                        .padding(4)
                        .background(.quaternary.opacity(0.45), in: RoundedRectangle(cornerRadius: 8))
                    }
                }
            }
        }
        if !onboarding { Divider() }
        field("How you want to work", .arrangements) {
            HStack(spacing: 8) {
                arrangementTile("Remote", "remote")
                arrangementTile("Hybrid", "hybrid")
                arrangementTile("In person", "in_person")
            }
            .focusable().focused($focus, equals: .arrangements)
            .accessibilityElement(children: .contain)
            .accessibilityLabel("How you want to work")
        }
        if draft.profile.places.arrangements.contains("remote") {
            field("Remote locations", .remote) {
                HStack(spacing: 8) {
                    toggleChoice("Canada or anywhere", $draft.profile.places.remote.canada)
                    toggleChoice("US-only", $draft.profile.places.remote.us)
                }
                .focusable().focused($focus, equals: .remote)
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Remote locations")
            }
        }
        field("Relocation", .relocate) {
            HStack {
                choice("Stay near this city", selected: !draft.profile.places.relocate) {
                    draft.profile.places.relocate = false
                }
                choice("Willing to relocate", selected: draft.profile.places.relocate) {
                    draft.profile.places.relocate = true
                }
            }
        }
        Text("City data: GeoNames, CC-BY 4.0")
            .font(.caption).foregroundStyle(.secondary)
    }

    @ViewBuilder
    private var pay: some View {
        field("Salary range", .salary, optional: true) {
            CanvasSalaryLayout { salaryControls }
        }
        field("Work eligibility", .authorization) {
            CanvasEligibilityGroups(canadaAuthorized: $draft.profile.eligibility.canada_authorized,
                canadaSponsorship: $draft.profile.eligibility.canada_needs_sponsorship,
                usAuthorized: $draft.profile.eligibility.us_authorized,
                usSponsorship: $draft.profile.eligibility.us_needs_sponsorship)
        }
    }

    @ViewBuilder
    private var salaryControls: some View {
        salaryInput("Minimum", text: $draft.minimum, field: .salary)
            .onSubmit { focus = .maximum }
        if onboarding { Text("to").foregroundStyle(.secondary) }
        salaryInput("Maximum", text: $draft.maximum, field: .maximum)
            .onSubmit { if onboarding { advance() } }
        currencyPicker
    }

    private var currencyPicker: some View {
        Picker("Currency", selection: $draft.profile.comp.currency) {
            Text("CAD").tag("CAD")
            Text("USD").tag("USD")
        }
        .pickerStyle(.radioGroup)
        .horizontalRadioGroupLayout()
        .labelsHidden()
        .accessibilityLabel("Currency")
    }

    private func salaryInput(_ title: String, text: Binding<String>, field: Field) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if !onboarding {
                Text(title)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            TextField("\(title) salary", text: text, prompt: Text(onboarding ? (field == .salary ? "Minimum" : "Optional maximum") : "Any"))
                .accessibilityLabel("\(title) salary")
                .disableAutocorrection(true)
                .focused($focus, equals: field)
            if !onboarding, let issue, issue.field == field {
                errorText(issue.message)
            }
        }
        .frame(width: 124, alignment: .leading)
    }

    private var reviewDetails: [(String, String)] {
        let profile = draft.value
        let roles = profile.targets.families.map { key in
            ProfileCatalog.bundled?.roles.families.first { $0.key == key }?.label ?? key
        } + profile.targets.titles
        let levels = [
            (profile.targets.entry, "Entry level"), (profile.targets.mid, "Mid level"),
            (profile.targets.senior, "Senior"), (profile.targets.internships, "Internships / co-op"),
        ].compactMap { $0.0 ? $0.1 : nil }
        let arrangements = profile.places.arrangements.map { key in
            switch key {
            case "remote": "Remote"
            case "hybrid": "Hybrid"
            case "in_person": "In person"
            default: key
            }
        }
        let remote = [(profile.places.remote.canada, "Canada or anywhere"), (profile.places.remote.us, "US-only")]
            .compactMap { $0.0 ? $0.1 : nil }
        let authorization = countries(
            canada: profile.eligibility.canada_authorized, us: profile.eligibility.us_authorized
        )
        let sponsorship = countries(
            canada: profile.eligibility.canada_needs_sponsorship, us: profile.eligibility.us_needs_sponsorship
        )
        return [
            ("Name", profile.candidate.name),
            ("Personal site", profile.candidate.personal_site ?? "—"),
            ("LinkedIn", profile.candidate.linkedin ?? "—"),
            ("Resume", profile.candidate.resume_name ?? "—"),
            ("Roles", joined(roles)),
            ("Levels", joined(levels)),
            ("Posting age", "Up to \(profile.targets.max_age_days) days"),
            ("Current city", (onboarding ? draft.catalogCity?.label : draft.cityLabel) ?? "—"),
            ("Work arrangements", joined(arrangements)),
            ("Remote locations", profile.places.remote.enabled ? joined(remote) : "—"),
            ("Relocation", profile.places.relocate ? "Willing to relocate" : "Stay near this city"),
            ("Salary range", salarySummary(profile.comp)),
            ("Work authorization", authorization),
            ("Sponsorship needed", sponsorship),
        ]
    }

    private var review: some View {
        Grid(alignment: .leading, horizontalSpacing: 24, verticalSpacing: 14) {
            ForEach(reviewDetails, id: \.0) { label, value in
                GridRow(alignment: .top) {
                    Text(label).font(.system(.headline, design: .rounded).weight(.semibold)).foregroundStyle(.secondary)
                    Text(value).frame(maxWidth: .infinity, alignment: .leading)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    private func field<Content: View>(
        _ label: String, _ field: Field, optional: Bool = false, @ViewBuilder content: () -> Content
    ) -> some View {
        ProfileFieldLayout(label: label, optional: optional, onboarding: onboarding) {
            content()
            if let issue, onboarding
                ? (issue.field == field || field == .salary && issue.field == .maximum)
                : (issue.field == field && field != .salary) {
                errorText(issue.message)
            }
        }
        .id(field)
    }

    private func errorText(_ text: String) -> some View {
        Text(text).font(.caption).foregroundStyle(.red)
    }

    private func choice(_ label: String, selected: Bool, help: String = "", action: @escaping () -> Void) -> some View {
        CanvasSingleChoice(title: label, selected: selected, action: action).help(help)
    }

    private func toggleChoice(_ label: String, _ value: Binding<Bool>) -> some View {
        CanvasChipChoice(title: label, selected: value.wrappedValue) { value.wrappedValue.toggle() }
    }

    private func choiceGroup<Content: View>(minimumWidth: CGFloat = 150, @ViewBuilder content: () -> Content) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: minimumWidth), alignment: .leading)],
                  alignment: .leading, spacing: 8, content: content)
    }

    private func membership(_ values: Binding<[String]>, _ key: String) -> Binding<Bool> {
        Binding { values.wrappedValue.contains(key) } set: { selected in
            if values.wrappedValue.contains(key) != selected {
                values.wrappedValue.toggleMembership(key)
            }
        }
    }

    private func arrangementTile(_ label: String, _ key: String) -> some View {
        let value = membership($draft.profile.places.arrangements, key)
        return CanvasTileChoice(title: label, selected: value.wrappedValue) {
            value.wrappedValue.toggle()
        }
    }

    private func chooseKind(_ key: String) {
        choosingKind = false
        guard draft.kind != key else { return }
        draft.kind = key
        draft.profile.targets.families = []
    }

    private func chooseCity(_ city: ProfileCatalog.City) {
        draft.profile.places.current_city = city.id
        draft.profile.places.home = city.searchLocation
        draft.profile.places.metros = [city.place]
        endCityEditing()
        focus = .arrangements
    }

    private func endCityEditing() {
        editingCity = false
        cityQuery = ""
        cityHighlight = nil
        focus = .city
    }

    private func addTitle() {
        let title = draft.pendingTitle.trimmed
        guard !title.isEmpty else {
            if onboarding { focus = .age }
            return
        }
        if !draft.profile.targets.titles.contains(where: { $0.caseInsensitiveCompare(title) == .orderedSame }) {
            draft.profile.targets.titles.append(title)
        }
        draft.pendingTitle = ""
    }

    private func chooseResume() {
        resumeIssue = nil
        showingResumePicker = true
    }

    private func removeResume() {
        draft.profile.candidate.resume_name = nil
        draft.resumeText = ""
        resumeIssue = nil
    }

    private func readResume(_ url: URL) throws {
        let accessed = url.startAccessingSecurityScopedResource()
        defer { if accessed { url.stopAccessingSecurityScopedResource() } }
        let text: String
        switch url.pathExtension.lowercased() {
        case "pdf":
            guard let document = PDFDocument(url: url) else { throw ResumeError.unreadablePDF }
            text = document.string ?? ""
        case "docx":
            text = try NSAttributedString(
                url: url, options: [.documentType: NSAttributedString.DocumentType.officeOpenXML],
                documentAttributes: nil
            ).string
        default:
            throw ResumeError.unsupported
        }
        guard !text.trimmed.isEmpty else { throw ResumeError.noText }
        draft.profile.candidate.resume_name = url.lastPathComponent
        draft.resumeText = text
        resumeIssue = nil
    }

    private func announce(_ text: String) {
        AccessibilityNotification.Announcement(text).post()
    }

    private func move(to destination: Step) {
        guard !saving else { return }
        step = destination
        if destination.rawValue > visited.rawValue { visited = destination }
        issue = nil
        focus = .heading
        announce(destination.title)
    }

    private func advance() {
        if step == .review {
            save()
            return
        }
        if let issue = check(step) {
            show(issue)
        } else if let next = Step(rawValue: step.rawValue + 1) {
            if step == .roles && !draft.pendingTitle.trimmed.isEmpty { addTitle() }
            move(to: next)
        }
    }

    private func save() {
        guard !saving else { return }
        if let invalid = Step.formSteps.lazy.compactMap({ check($0) }).first {
            show(invalid)
            return
        }
        if !draft.pendingTitle.trimmed.isEmpty { addTitle() }
        submitted = draft
        var profile = draft.value
        if onboarding { profile.onboarding.completed_at = nil }
        model.saveProfile(profile, resumeText: draft.resumeText)
    }

    private func show(_ error: Issue) {
        if onboarding { move(to: error.step) }
        issue = error
        announce(error.message)
        guard onboarding else {
            profileTab = error.step
            profileValidationRequest = UUID()
            return
        }
        Task { @MainActor in
            await Task.yield()
            reveal(error, in: wizardScroll)
        }
    }

    private func reveal(_ error: Issue, in scroll: ScrollViewProxy?) {
        scroll?.scrollTo(error.field == .maximum ? Field.salary : error.field, anchor: .center)
        focus = error.field
    }

    private func check(_ step: Step) -> Issue? {
        switch step {
        case .you:
            if draft.profile.candidate.name.trimmed.isEmpty {
                return Issue(step, .name, "Enter your name.")
            }
        case .roles:
            guard let kind = draft.kind else { return Issue(step, .kind, "Choose the kind of work you want.") }
            let hasTitles = !draft.profile.targets.titles.isEmpty || !draft.pendingTitle.trimmed.isEmpty
            if kind == "other" && !hasTitles && draft.profile.targets.families.isEmpty {
                return Issue(step, .titles, "Type at least one job title.")
            }
            if !hasTitles && draft.profile.targets.families.isEmpty {
                return Issue(step, .areas, "Choose an area or type an exact title.")
            }
            if let age = draft.age.trimmed.nilIfEmpty, !(Int(age).map { (1...90).contains($0) } ?? false) {
                return Issue(step, .age, "Enter a whole number from 1 to 90.")
            }
        case .places:
            let hasCity = onboarding ? draft.catalogCity != nil : draft.cityLabel != nil
            if !hasCity && !draft.profile.places.relocate {
                return Issue(step, .city, "Choose your current city or select Willing to relocate.")
            }
            let places = draft.profile.places
            if places.arrangements.isEmpty {
                return Issue(step, .arrangements, "Choose Remote, Hybrid, or In person.")
            }
            if places.arrangements.contains("remote") && !places.remote.canada && !places.remote.us {
                return Issue(step, .remote, "Choose at least one remote location.")
            }
        case .pay:
            let minimum = Int(draft.minimum.trimmed.nilIfEmpty ?? "0")
            let maximum = Int(draft.maximum.trimmed.nilIfEmpty ?? "0")
            guard let minimum, minimum >= 0 else {
                return Issue(step, .salary, "Enter a whole number of zero or more.")
            }
            guard let maximum, maximum == 0 || maximum >= minimum else {
                return Issue(step, .maximum, "Enter a maximum at least as high as the minimum, or leave it blank.")
            }
        case .review:
            break
        }
        return nil
    }

    private func countries(canada: Bool, us: Bool) -> String {
        joined([(canada, "Canada"), (us, "United States")].compactMap { $0.0 ? $0.1 : nil })
    }

    private func joined(_ values: [String]) -> String { values.isEmpty ? "—" : values.joined(separator: ", ") }

    private func salarySummary(_ comp: Profile.Compensation) -> String {
        switch (comp.amount, comp.max_amount) {
        case (0, 0): "—"
        case (let low, 0): "\(low.formatted())+ \(comp.currency)"
        case (let low, let high): "\(low.formatted())–\(high.formatted()) \(comp.currency)"
        }
    }
}

private enum Step: Int, CaseIterable, Identifiable {
    case you, roles, places, pay, review

    static let formSteps = Self.allCases.filter { $0 != .review }
    var id: Self { self }

    var title: String {
        switch self {
        case .you: "About you"
        case .roles: "Roles"
        case .places: "Places"
        case .pay: "Pay & eligibility"
        case .review: "Review"
        }
    }


}

private enum Field: Hashable {
    case heading, panel, name, site, linkedin, resume, kind, areas, titles, levels, age
    case city, arrangements, remote, relocate, salary, maximum, currency, authorization, sponsorship
}

private struct Issue {
    let step: Step
    let field: Field
    let message: String

    init(_ step: Step, _ field: Field, _ message: String) {
        self.step = step
        self.field = field
        self.message = message
    }
}

private struct Draft: Equatable {
    var profile: Profile
    var kind: String?
    var site: String
    var linkedin: String
    var age: String
    var minimum: String
    var maximum: String
    var pendingTitle = ""
    var resumeText: String?

    init(_ profile: Profile) {
        self.profile = profile
        self.profile.places.relocate = profile.places.relocate || profile.eligibility.willing_to_relocate == true
        let known = ProfileCatalog.bundled?.roles.families
        kind = profile.targets.families.lazy.compactMap { key in known?.first { $0.key == key }?.kind }.first
            ?? ((profile.targets.titles.isEmpty && profile.targets.families.isEmpty) ? nil : "other")
        site = profile.candidate.personal_site ?? ""
        linkedin = profile.candidate.linkedin ?? ""
        age = String(profile.targets.max_age_days)
        minimum = profile.comp.amount == 0 ? "" : String(profile.comp.amount)
        maximum = profile.comp.max_amount == 0 ? "" : String(profile.comp.max_amount)
    }

    var catalogCity: ProfileCatalog.City? {
        guard let key = profile.places.current_city else { return nil }
        return ProfileCatalog.bundled?.cities.first { $0.id == key }
    }

    var cityLabel: String? {
        if let catalogCity { return catalogCity.label }
        return profile.places.metros.first?.label ?? profile.places.home.nilIfEmpty
    }

    mutating func clearCity() {
        profile.places.current_city = nil
        profile.places.home = ""
        profile.places.metros = []
    }

    var value: Profile {
        var result = profile
        result.candidate.name = profile.candidate.name.trimmed
        result.candidate.personal_site = site.trimmed.nilIfEmpty
        result.candidate.linkedin = linkedin.trimmed.nilIfEmpty
        if resumeText != nil { result.candidate.resume_path = Profile.Candidate().resume_path }
        result.targets.max_age_days = Int(age.trimmed) ?? 7
        result.comp.amount = Int(minimum.trimmed) ?? 0
        result.comp.max_amount = Int(maximum.trimmed) ?? 0
        result.places.remote.enabled = result.places.arrangements.contains("remote")
            && (result.places.remote.canada || result.places.remote.us)
        result.eligibility.willing_to_relocate = result.places.relocate
        return result
    }
}

private enum ResumeError: LocalizedError {
    case unreadablePDF, unsupported, noText

    var errorDescription: String? {
        switch self {
        case .unreadablePDF: "Could not open that PDF."
        case .unsupported: "Choose a PDF or DOCX."
        case .noText: "That file holds no text to read."
        }
    }
}

private extension String {
    var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
    var nilIfEmpty: String? { isEmpty ? nil : self }
}

private extension Array where Element == String {
    mutating func toggleMembership(_ key: String) {
        if let index = firstIndex(of: key) {
            remove(at: index)
        } else {
            append(key)
        }
    }
}
