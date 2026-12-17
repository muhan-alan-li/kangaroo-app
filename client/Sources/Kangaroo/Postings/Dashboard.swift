import SwiftUI

private enum DashboardSection: String, CaseIterable, Identifiable {
    case postings = "Postings"
    case shortlist = "Shortlist"
    case applied = "Applied"

    var id: Self { self }

    var icon: String {
        switch self {
        case .postings: "tray"
        case .shortlist: "bookmark"
        case .applied: "checkmark.circle"
        }
    }

    var emptyMessage: String {
        switch self {
        case .postings: "New matches appear here after a scan."
        case .shortlist: "Generate a brief for a posting to shortlist it."
        case .applied: "Mark a posting applied after you apply on the employer’s site."
        }
    }

    var emptyTitle: String {
        switch self {
        case .postings: "No Postings"
        case .shortlist: "No Shortlisted Postings"
        case .applied: "No Applied Postings"
        }
    }

    func rows(from snapshot: DashboardSnapshot?) -> [PostingRow] {
        guard let snapshot else { return [] }
        switch self {
        case .postings: return snapshot.open
        case .shortlist: return snapshot.shortlisted
        case .applied: return snapshot.applied
        }
    }
}

struct DashboardView: View {
    @ObservedObject var model: AppModel
    @State private var section: DashboardSection = .postings
    @State private var forceSetupOnLaunch = DashboardView.hasSetupPreview
    @State private var openFirstOnLaunch = ProcessInfo.processInfo.arguments.contains("--open-first")
    @State private var searchText = ""
    @State private var locationSelection: PostingLocationFilter?
    @State private var showsLocationFilter = false
    @State private var locationQuery = ""
    @State private var selectedID: String?
    @State private var markedIDs: Set<String> = []
    @State private var newestFirst = true
    @State private var page = 0
    @State private var hoveredSection: DashboardSection?
    @FocusState private var searchFocused: Bool
    @FocusState private var locationSearchFocused: Bool
    private var palette = WorkspacePalette()

    private let columnHeaderHeight: CGFloat = 33
    private let paginationHeight: CGFloat = 32

    private static var hasSetupPreview: Bool {
        let arguments = ProcessInfo.processInfo.arguments
        guard let raw = arguments.drop(while: { $0 != "--setup-step" }).dropFirst().first,
              let step = Int(raw) else { return false }
        return (0...4).contains(step)
    }

    private var isConnected: Bool {
        if case .connected = model.connection { return true }
        return false
    }

    private var isScanning: Bool {
        if case .running = model.scanState { return true }
        return false
    }

    private var hasScanStatus: Bool {
        switch model.scanState {
        case .running, .error: true
        case .idle: model.snapshot?.lastScan?.finishedAt != nil
        }
    }

    private var tiers: [TierOption] {
        if let configured = model.snapshot?.tiers, !configured.isEmpty { return configured }
        let keys = DashboardSection.allCases.flatMap { $0.rows(from: model.snapshot).compactMap(\.tier) }
        return Set(keys).sorted().map { key in
            TierOption(key: key, label: key.replacingOccurrences(of: "_", with: " ").capitalized)
        }
    }

    private var filteredRows: [PostingRow] {
        let terms = searchText.split(whereSeparator: \.isWhitespace)
        let labels = tierLabels
        let rows = section.rows(from: model.snapshot).filter { row in
            guard locationSelection?.matches(row) ?? true else { return false }
            guard !terms.isEmpty else { return true }
            let fields = [row.title, row.company, row.normalizedLocationText, row.location, row.tier.flatMap { labels[$0] }]
                .compactMap { $0 }
            return terms.allSatisfy { term in
                fields.contains { $0.localizedStandardContains(String(term)) }
            }
        }
        return rows.sorted { left, right in
            switch (left.posted, right.posted) {
            case let (left?, right?): newestFirst ? left > right : left < right
            case (_?, nil): true
            case (nil, _): false
            }
        }
    }

    private var tierLabels: [String: String] {
        Dictionary(tiers.map { ($0.key, $0.label) }, uniquingKeysWith: { first, _ in first })
    }

    private var markedOpenIDs: [String] {
        (model.snapshot?.open ?? []).map(\.id).filter(markedIDs.contains)
    }

    var body: some View {
        Group {
            if model.snapshot == nil {
                startupContent
            } else if model.setupRequired {
                ProfileEditor(model: model, onboarding: true)
            } else {
                navigation
            }
        }
        .background(palette.canvas)
        .onChange(of: model.snapshot != nil, initial: true) { _, hasSnapshot in
            guard hasSnapshot, forceSetupOnLaunch else { return }
            model.walkThroughSetup()
            forceSetupOnLaunch = false
        }
        .onChange(of: model.snapshot?.open.first?.id, initial: true) { _, id in
            if openFirstOnLaunch, let id {
                openFirstPosting(id)
            }
        }
        .onChange(of: selectedID) { _, id in
            if let id { model.requestDetail(id) } else { model.clearDetail() }
        }
        .onChange(of: model.setupRequired) { wasRequired, isRequired in
            if isRequired { selectedID = nil }
            if wasRequired && !isRequired { section = .postings }
        }
    }

    private var startupContent: some View {
        Group {
            switch model.connection {
            case .connecting, .connected:
                ProgressView("Connecting to Kangaroo…")
            case .disconnected(let reason):
                ContentUnavailableView {
                    Label("Server Unavailable", systemImage: "exclamationmark.circle")
                } description: {
                    Text(reason)
                } actions: {
                    Button("Try Again", action: model.refresh)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var navigation: some View {
        GeometryReader { geometry in
            HStack(spacing: 0) {
                navigationSidebar
                    .frame(width: geometry.size.width < 980 ? 154 : 182)
                workspace
                    .modifier(WorkspacePanel())
                    .padding([.top, .trailing, .bottom], 8)
            }
        }
        .onChange(of: section) {
            page = 0
            selectedID = nil
        }
        .onChange(of: searchText) { filtersChanged() }
        .onChange(of: locationSelection) { filtersChanged() }
        .onChange(of: newestFirst) { page = 0 }
        .onChange(of: model.snapshot?.open.map(\.id)) { _, open in
            markedIDs.formIntersection(open ?? [])
        }
    }

    private var workspace: some View {
        pipeline
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .safeAreaInset(edge: .top, spacing: 0) {
                if case .disconnected(let reason) = model.connection {
                    HStack {
                        Label(reason, systemImage: "exclamationmark.circle")
                            .font(.callout)
                        Spacer()
                        Button("Reconnect", action: model.refresh)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
                    .background(palette.recessed)
                }
            }
    }

    private func filtersChanged() {
        page = 0
        if let selectedID, !filteredRows.contains(where: { $0.id == selectedID }) {
            self.selectedID = nil
        }
    }

    private var scanButton: some View {
        Group {
            if isScanning {
                Button("Cancel Scan", systemImage: "stop.circle", action: model.cancelScan)
                    .disabled(!isConnected)
                    .help("Cancel the current scan")
            } else {
                Button("Scan Now", systemImage: "arrow.clockwise", action: model.scan)
                    .disabled(!isConnected)
                    .help("Scan for new postings")
            }
        }
    }

    private var navigationSidebar: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 9) {
                WorkspaceMark()
                Text("Kangaroo")
                    .font(.callout.weight(.semibold))
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 20)
            .accessibilityElement(children: .combine)

            sidebarHeading("Pipeline")
            ForEach(DashboardSection.allCases) { item in
                sidebarTab(item)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10)
        // The window controls occupy the top of the sidebar in the full-height layout.
        .padding(.top, 46)
        .padding(.bottom, 8)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }

    private func sidebarHeading(_ title: String) -> some View {
        Text(title)
            .font(.caption.weight(.semibold))
            .foregroundStyle(palette.muted)
            .padding(.horizontal, 8)
            .padding(.bottom, 6)
            .accessibilityAddTraits(.isHeader)
    }

    private func sidebarTab(_ item: DashboardSection) -> some View {
        let selected = section == item
        let count = item.rows(from: model.snapshot).count
        return Button {
            section = item
        } label: {
            HStack(spacing: 0) {
                HStack(spacing: 9) {
                    Image(systemName: item.icon)
                        .foregroundStyle(selected ? .primary : palette.muted)
                        .frame(width: 16)
                        .accessibilityHidden(true)
                    Text(item.rawValue)
                        .fontWeight(selected ? .semibold : .regular)
                        .lineLimit(1)
                }
                Spacer(minLength: 7)
                Text(count, format: .number)
                    .font(WorkspaceType.metadata)
                    .foregroundStyle(palette.muted)
                    .lineLimit(1)
            }
            .font(.callout)
            .padding(.horizontal, 8)
            .frame(height: 30)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(selected ? palette.selection : hoveredSection == item ? palette.hover : .clear,
                        in: RoundedRectangle(cornerRadius: 5))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { inside in
            if inside { hoveredSection = item }
            else if hoveredSection == item { hoveredSection = nil }
        }
        .accessibilityLabel(item.rawValue)
        .accessibilityValue(count.formatted())
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    @ViewBuilder private var scanStatus: some View {
        if isScanning {
            HStack(spacing: 6) {
                ProgressView().controlSize(.small).accessibilityHidden(true)
                Text("Scanning…")
            }
        } else if case .error(let message) = model.scanState {
            Label("Scan Failed", systemImage: "exclamationmark.circle")
                .help(message)
        } else if let lastScan = model.snapshot?.lastScan, let finished = lastScan.finishedAt {
            let timestamp = dashboardTimestamp(finished)
            Text("Last scan \(timestamp)")
                .help("Last scan \(timestamp)")
        }
    }

    private var pipeline: some View {
        GeometryReader { geometry in
            let detailWidth = min(500, max(316, geometry.size.width * 0.42))
            let tableWidth = geometry.size.width - (selectedID == nil ? 0 : detailWidth + 1)
            VStack(spacing: 0) {
                pipelineControls
                WorkspaceRule()
                HStack(spacing: 0) {
                    pipelineContent(compact: tableWidth < 520)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    if let selectedID {
                        WorkspaceRule(vertical: true)
                        postingPane(id: selectedID)
                            .frame(width: detailWidth)
                            .frame(maxHeight: .infinity)
                    }
                }
            }
        }
    }

    private func postingPane(id: String) -> some View {
        Group {
            if let detail = model.postingDetail, detail.row.id == id {
                DashboardPostingDetail(model: model, detail: detail, showsBrief: section == .shortlist) {
                    selectedID = nil
                }
                .id(id)
            } else {
                VStack(spacing: 0) {
                    HStack {
                        Spacer()
                        PostingPaneCloseButton { selectedID = nil }
                    }
                    .padding(.horizontal, 14)
                    .frame(height: columnHeaderHeight)
                    .background(palette.recessed)
                    WorkspaceRule()
                    ProgressView("Loading posting…")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
    }

    private func pipelineContent(compact: Bool) -> some View {
        VStack(spacing: 0) {
            results(compact: compact)
            if let message = model.message {
                WorkspaceRule()
                Text(message)
                    .font(.callout)
                    .foregroundStyle(palette.muted)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
            }
            if section == .postings || hasScanStatus {
                WorkspaceRule()
                statusBar
            }
        }
    }

    private var pipelineControls: some View {
        HStack(spacing: 8) {
            WorkspaceTitle(title: section.rawValue)
            Spacer(minLength: 12)
            searchField
                .frame(minWidth: 138, maxWidth: 264)
            locationFilter
                .buttonStyle(.bordered)
                .frame(maxWidth: 200, alignment: .trailing)
                .fixedSize(horizontal: true, vertical: false)
            scanButton
                .buttonStyle(.bordered)
                .fixedSize()
        }
        .controlSize(.regular)
        .padding(.horizontal, 14)
        .frame(height: 50)
    }

    private var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(palette.muted)
                .accessibilityHidden(true)
            TextField("Search postings", text: $searchText)
                .textFieldStyle(.plain)
                .focused($searchFocused)
            if !searchText.isEmpty {
                Button("Clear Search", systemImage: "xmark.circle.fill") {
                    searchText = ""
                    searchFocused = true
                }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .foregroundStyle(.secondary)
            }
        }
        .font(.callout)
        .padding(.horizontal, 8)
        .frame(height: 25)
        .background(palette.recessed, in: RoundedRectangle(cornerRadius: 6))
        .overlay {
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(searchFocused ? palette.accent : palette.rule)
                .allowsHitTesting(false)
        }
        .onTapGesture { searchFocused = true }
    }

    private var locationFilter: some View {
        Button {
            locationQuery = ""
            showsLocationFilter.toggle()
        } label: {
            Label(locationSelection?.label ?? "All Locations",
                  systemImage: locationSelection == nil ? "mappin" : "mappin.circle.fill")
                .lineLimit(1)
                .foregroundStyle(locationSelection == nil ? .primary : palette.accent)
        }
        .help(locationSelection.map { "Filtering by \($0.label)" } ?? "Filter by location")
        .popover(isPresented: $showsLocationFilter, arrowEdge: .bottom) {
            locationChoices
        }
    }

    private var locationChoices: some View {
        let terms = locationQuery.split(whereSeparator: \.isWhitespace)
        let available = terms.isEmpty ? [] : Set(section.rows(from: model.snapshot).flatMap {
            $0.normalizedLocation?.filters ?? []
        })
        let matching = available.filter { option in
            terms.allSatisfy { option.label.localizedStandardContains(String($0)) }
        }
        .sorted { $0.label.localizedStandardCompare($1.label) == .orderedAscending }
        return VStack(alignment: .leading, spacing: 8) {
            TextField("Search locations", text: $locationQuery)
                .focused($locationSearchFocused)
                .onAppear { locationSearchFocused = true }
                .onSubmit { if matching.count == 1 { selectLocation(matching.first) } }
            if locationSelection != nil {
                Button("Clear Location Filter") { selectLocation(nil) }
            }
            if !terms.isEmpty {
                List {
                    if matching.contains(.remote) { locationChoice(.remote) }
                    ForEach(PostingLocationFilter.Group.allCases, id: \.self) { group in
                        locationSection(group.rawValue, options: matching.filter { $0.group == group })
                    }
                    if matching.isEmpty {
                        Text("No matching locations").foregroundStyle(.secondary)
                    }
                }
                .listStyle(.plain)
                .scrollContentBackground(.hidden)
            }
        }
        .padding(12)
        .frame(width: 320, height: terms.isEmpty ? nil : 320)
        .background(palette.surface)
    }

    @ViewBuilder
    private func locationSection(_ title: String, options: [PostingLocationFilter]) -> some View {
        if !options.isEmpty {
            Section(title) {
                ForEach(options, id: \.self) { locationChoice($0) }
            }
        }
    }

    private func locationChoice(_ option: PostingLocationFilter) -> some View {
        Button { selectLocation(option) } label: {
            HStack {
                Text(option.label)
                Spacer()
                if option == locationSelection {
                    Image(systemName: "checkmark").accessibilityHidden(true)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(option == locationSelection ? .isSelected : [])
    }

    private func selectLocation(_ option: PostingLocationFilter?) {
        locationSelection = option
        showsLocationFilter = false
    }

    private func results(compact: Bool) -> some View {
        GeometryReader { geometry in
            let rowHeight: CGFloat = compact ? 40 : 34
            let rowSpace = geometry.size.height - columnHeaderHeight - paginationHeight - 2
            let pageSize = max(1, Int(rowSpace / rowHeight))
            let rows = filteredRows
            let pageCount = max(1, (rows.count + pageSize - 1) / pageSize)
            let currentPage = min(page, pageCount - 1)
            let firstIndex = currentPage * pageSize
            let pageRows = Array(rows.dropFirst(firstIndex).prefix(pageSize))
            VStack(spacing: 0) {
                if rows.isEmpty {
                    emptyResults
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    table(pageRows, width: geometry.size.width, rowHeight: rowHeight, compact: compact)
                    WorkspaceRule()
                    pagination(firstIndex: firstIndex, visibleCount: pageRows.count, total: rows.count,
                               current: currentPage, pageCount: pageCount)
                }
            }
            .onChange(of: pageCount) { _, count in page = min(page, count - 1) }
        }
    }

    private var emptyResults: some View {
        Group {
            if locationSelection != nil || searchText.contains(where: { !$0.isWhitespace }) {
                ContentUnavailableView {
                    Label("No Matching Postings", systemImage: "line.3.horizontal.decrease.circle")
                } actions: {
                    Button("Clear Filters") {
                        searchText = ""
                        locationSelection = nil
                    }
                }
            } else {
                ContentUnavailableView(section.emptyTitle, systemImage: section.icon,
                                       description: Text(section.emptyMessage))
            }
        }
    }

    private func table(_ rows: [PostingRow], width: CGFloat, rowHeight: CGFloat, compact: Bool) -> some View {
        let columns = PostingColumnLayout(width: width, compact: compact, showsSelection: section == .postings)
        return VStack(spacing: 0) {
            postingLine(
                columns,
                select: Group {
                    if compact {
                        Image(systemName: "checkmark.square")
                            .accessibilityLabel("Select")
                            .help("Select postings for a brief")
                    } else {
                        Text("Select")
                    }
                },
                date: Button {
                    newestFirst.toggle()
                } label: {
                    Label(compact ? "Posted" : "Date Posted",
                          systemImage: newestFirst ? "chevron.down" : "chevron.up")
                        .labelStyle(PostingSortLabelStyle())
                }
                .buttonStyle(.plain)
                .accessibilityValue(newestFirst ? "Newest first" : "Oldest first"),
                location: Text("Location"),
                title: Text("Title"),
                company: Text("Company")
            )
            .font(.caption.weight(.semibold))
            .foregroundStyle(palette.muted)
            .padding(.horizontal, 8) // Match the plain list's outer row inset.
            .frame(height: columnHeaderHeight)
            .background(palette.recessed)
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Posting columns")
            WorkspaceRule()

            List(rows, selection: $selectedID) { row in
                let location = row.normalizedLocationText ?? "—"
                postingLine(
                    columns,
                    select: Toggle(isOn: markBinding(row.id)) {
                        Text("Select \(row.title) at \(row.company) for a brief")
                    }
                    .toggleStyle(.checkbox)
                    .labelsHidden(),
                    date: Text(dashboardPostingDate(row.posted))
                        .font(WorkspaceType.metadata)
                        .foregroundStyle(palette.muted),
                    location: Text(location).foregroundStyle(palette.muted).help(row.locationTooltip ?? location),
                    title: Text(row.title).fontWeight(.medium).lineLimit(compact ? 2 : 1).help(row.title),
                    company: Text(row.company).foregroundStyle(palette.muted).help(row.company)
                )
                .font(.callout)
                .frame(height: rowHeight)
                .contentShape(Rectangle())
                .listRowInsets(EdgeInsets())
                .listRowSeparator(.hidden)
                .listRowBackground(
                    VStack(spacing: 0) {
                        Spacer(minLength: 0)
                        WorkspaceRule().padding(.horizontal, columns.inset)
                    }
                    .allowsHitTesting(false)
                )
                .tag(row.id)
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .tint(palette.muted)
        }
    }

    private func postingLine<Select: View, Date: View, Location: View, Title: View, Company: View>(
        _ columns: PostingColumnLayout, select: Select, date: Date, location: Location,
        title: Title, company: Company
    ) -> some View {
        HStack(spacing: columns.spacing) {
            if columns.showsSelection {
                select.lineLimit(1).frame(width: columns.selection, alignment: .leading)
            }
            date.lineLimit(1).frame(width: columns.date, alignment: .leading)
            location.lineLimit(1).frame(width: columns.location, alignment: .leading)
            title.frame(maxWidth: .infinity, alignment: .leading)
            company.lineLimit(1).frame(width: columns.company, alignment: .leading)
        }
        .padding(.horizontal, columns.inset)
    }

    private func pagination(firstIndex: Int, visibleCount: Int, total: Int, current: Int, pageCount: Int) -> some View {
        HStack {
            Text("\(firstIndex + 1)–\(firstIndex + visibleCount) of \(total)")
                .font(WorkspaceType.metadata)
                .foregroundStyle(palette.muted)
            Spacer()
            if pageCount > 1 {
                Button("Previous Page", systemImage: "chevron.left") { page = current - 1 }
                    .disabled(current == 0)
                Text("Page \(current + 1) of \(pageCount)")
                    .font(WorkspaceType.metadata)
                    .foregroundStyle(palette.muted)
                Button("Next Page", systemImage: "chevron.right") { page = current + 1 }
                    .disabled(current + 1 >= pageCount)
            }
        }
        .labelStyle(.iconOnly)
        .controlSize(.small)
        .padding(.horizontal, 16)
        .frame(height: paginationHeight)
    }

    private var statusBar: some View {
        VStack(alignment: .leading, spacing: 8) {
            if section == .postings, !markedOpenIDs.isEmpty, model.snapshot?.briefsEnabled != true {
                Text("Configure an inference provider in Settings to generate briefs.")
            }
            HStack {
                scanStatus.font(WorkspaceType.metadata).lineLimit(1)
                Spacer(minLength: 8)
                if section == .postings { briefControls.fixedSize() }
            }
        }
        .font(.callout)
        .foregroundStyle(palette.muted)
        .controlSize(.small)
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
    }

    private var briefControls: some View {
        let count = markedOpenIDs.count
        return HStack(spacing: 8) {
            if count > 0 { Text("\(count) selected").font(WorkspaceType.metadata) }
            Button("Select All") { markedIDs.formUnion(filteredRows.map(\.id)) }
                .disabled(filteredRows.isEmpty)
            Button("Clear") { markedIDs.removeAll() }
                .disabled(count == 0)
            Button("Generate Briefs") {
                model.makeBriefs(markedOpenIDs)
                markedIDs.removeAll()
            }
            .buttonStyle(.borderedProminent)
            .tint(palette.action)
            .disabled(count == 0 || !isConnected || model.snapshot?.briefsEnabled != true)
            .help(model.snapshot?.briefsEnabled == true ? "Generate briefs for the selected postings" : "Configure an inference provider in Settings to generate briefs")
        }
    }

    private func markBinding(_ id: String) -> Binding<Bool> {
        Binding {
            markedIDs.contains(id)
        } set: { marked in
            if marked { markedIDs.insert(id) }
            else { markedIDs.remove(id) }
        }
    }

    private func openFirstPosting(_ id: String) {
        guard !model.setupRequired, !forceSetupOnLaunch else { return }
        openFirstOnLaunch = false
        if section != .postings {
            section = .postings
            // The section change clears the old selection before opening the row.
            Task { @MainActor in selectedID = id }
        } else {
            selectedID = id
        }
    }
}

private struct PostingColumnLayout {
    let width: CGFloat
    let compact: Bool
    let showsSelection: Bool

    var inset: CGFloat { compact ? 10 : 16 }
    var spacing: CGFloat { compact ? 7 : 14 }
    var selection: CGFloat { compact ? 20 : 38 }
    var date: CGFloat { compact ? 55 : 82 }
    var location: CGFloat { compact ? 72 : min(230, width * 0.205) }
    var company: CGFloat { compact ? 64 : min(155, width * 0.145) }
}

private struct PostingSortLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 5) {
            configuration.title
            configuration.icon.font(.system(size: 8, weight: .semibold))
        }
    }
}

func dashboardPostingDate(_ value: String?) -> String {
    guard let value else { return "—" }
    let pieces = value.split(separator: "-").compactMap { Int($0) }
    guard pieces.count == 3,
          let day = Calendar.current.date(from: DateComponents(year: pieces[0], month: pieces[1], day: pieces[2]))
    else { return value }
    let ago = Calendar.current.dateComponents([.day], from: day, to: Calendar.current.startOfDay(for: .now)).day
    switch ago {
    case 0: return "Today"
    case 1: return "Yesterday"
    default: return day.formatted(.dateTime.month(.abbreviated).day())
    }
}

func dashboardTimestamp(_ value: String?) -> String {
    guard let value else { return "—" }
    let fractionalSeconds = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
    guard let date = (try? Date(value, strategy: .iso8601))
            ?? (try? Date(value, strategy: fractionalSeconds))
    else { return value }
    return date.formatted(.dateTime.month(.abbreviated).day().hour().minute())
}
