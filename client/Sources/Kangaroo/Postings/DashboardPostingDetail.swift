import SwiftUI

struct DashboardPostingDetail: View {
    @ObservedObject var model: AppModel
    let detail: PostingDetail
    let close: () -> Void
    private var palette = WorkspacePalette()
    @State private var locationsExpanded = false

    init(model: AppModel, detail: PostingDetail, close: @escaping () -> Void) {
        self.model = model
        self.detail = detail
        self.close = close
    }

    private var row: PostingRow { detail.row }
    private var locationHeading: String? { row.normalizedLocationText ?? row.location }
    private var isConnected: Bool {
        if case .connected = model.connection { return true }
        return false
    }
    private var tierLabel: String? {
        guard let key = row.tier else { return nil }
        return model.snapshot?.tiers.first { $0.key == key }?.label ?? key
    }
    private var flags: [String] {
        var flags: [String] = []
        if detail.levelIi { flags.append("Level II title") }
        if detail.requiresUsWorkAuth { flags.append("US work authorization") }
        if detail.belowCompFloor { flags.append("Below pay floor") }
        return flags
    }
    private var listingURL: URL? {
        guard let rawURL = row.url, let url = URL(string: rawURL), let scheme = url.scheme?.lowercased(),
              ["http", "https"].contains(scheme), url.host != nil else { return nil }
        return url
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Spacer(minLength: 0)
                PostingPaneCloseButton(close: close)
            }
            .controlSize(.small)
            .padding(.horizontal, 14)
            .frame(height: 33)
            .background(palette.recessed)
            WorkspaceRule()
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    header
                    WorkspaceRule()
                    postingContent
                }
                .font(.callout)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(20)
            }
            WorkspaceRule()
            applicationActions
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Posting details")
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let company = nonempty(row.company) {
                Text(company)
                    .font(.callout.weight(.medium))
                    .foregroundStyle(palette.muted)
            }
            Text(row.title)
                .font(WorkspaceType.detailTitle)
                .accessibilityAddTraits(.isHeader)
                .fixedSize(horizontal: false, vertical: true)
            if let locationHeading {
                if row.normalizedLocation?.multiple == true || (row.normalizedLocation?.reportedCount ?? 0) > 1 || (row.normalizedLocation?.alternatives?.count ?? 0) > 1 {
                    DisclosureGroup(isExpanded: $locationsExpanded) {
                        if let location = row.normalizedLocation {
                            let alternatives = location.alternatives ?? []
                            ForEach(Array(alternatives.enumerated()), id: \.offset) { _, alternative in
                                Text(alternative.label)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            let omitted = max(0, (location.reportedCount ?? 0) - alternatives.count)
                            if omitted > 0 {
                                Text(omitted == 1 ? "1 location not identified by the source" : "\(omitted) locations not identified by the source")
                                    .foregroundStyle(.secondary)
                            } else if alternatives.isEmpty {
                                Text("The source did not identify individual locations.")
                                    .foregroundStyle(.secondary)
                            }
                        }
                    } label: { Text(locationHeading) }
                    .foregroundStyle(palette.muted)
                } else {
                    Text(locationHeading).foregroundStyle(palette.muted)
                        .help(row.locationTooltip ?? locationHeading)
                }
            }
            if row.appliedAt != nil {
                Label("Applied", systemImage: "checkmark.circle")
                    .font(.caption.weight(.medium)).foregroundStyle(palette.accent)
                    .padding(.horizontal, 7).padding(.vertical, 3)
                    .background(palette.selection, in: RoundedRectangle(cornerRadius: 4))
            }
            postingFacts
        }
    }

    @ViewBuilder private var postingFacts: some View {
        let pay = nonempty(detail.salaryRaw)
        if pay != nil || row.posted != nil || row.expiresOn != nil {
            factRows([
                ("Pay", pay),
                ("Posted", row.posted.map { dashboardPostingDate($0) }),
                ("Deadline", row.expiresOn.map { dashboardPostingDate($0) }),
            ])
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(palette.recessed, in: RoundedRectangle(cornerRadius: 6))
            .padding(.top, 4)
        }
    }

    private var postingContent: some View {
        VStack(alignment: .leading, spacing: 20) {
            if let summary = detail.summary, hasContent(summary) {
                bulletSection("Required qualifications", summary.requiredQualifications)
                bulletSection("Responsibilities", summary.responsibilities)
                bulletSection("Nice to have", summary.preferredQualifications)
                bulletSection("Work conditions", summary.workConditions)
            } else {
                Text(listingURL == nil
                     ? "A posting summary is unavailable."
                     : "A posting summary is unavailable. Open the posting for details.")
                    .foregroundStyle(.secondary)
            }
            if !flags.isEmpty {
                bulletSection("Screening flags", flags)
            }
            let matchFacts = [
                ("Location tier", tierLabel),
                ("Keyword score", row.score.map { String($0) }),
                ("Keywords", keywordList(detail.keywords)),
                ("Skills held", keywordList(detail.skillsHave)),
                ("Skills gap", keywordList(detail.skillsGap)),
            ]
            if matchFacts.contains(where: { $0.1 != nil }) {
                DisclosureGroup("Match details") {
                    factRows(matchFacts).padding(.top, 8)
                }
                .foregroundStyle(palette.muted)
            }
            DisclosureGroup("Listing details") {
                factRows([
                    ("Listed location", row.location),
                    ("Source", row.source),
                    ("Board", row.ats),
                    ("Description source", detail.descriptionSource),
                ])
                .padding(.top, 8)
            }
            .foregroundStyle(palette.muted)
        }
    }

    private var applicationActions: some View {
        HStack(spacing: 8) {
            Button(row.appliedAt == nil ? "Mark Applied" : "Undo Applied",
                   systemImage: row.appliedAt == nil ? "checkmark.circle" : "arrow.uturn.backward") {
                if row.appliedAt == nil { model.apply(row.id) } else { model.unapply(row.id) }
            }
            .buttonStyle(.bordered).fixedSize().disabled(!isConnected)
            .help(row.appliedAt == nil ? "Record that you applied on the employer’s site." : "Remove the applied mark.")
            Spacer(minLength: 0)
            if let listingURL {
                Link(destination: listingURL) { Label("Open Posting", systemImage: "arrow.up.right") }
                    .buttonStyle(.borderedProminent).tint(palette.action).fixedSize()
            }
        }
        .controlSize(.regular)
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(palette.surface)
    }

    @ViewBuilder private func bulletSection(_ title: String, _ values: [String]) -> some View {
        let items = values.compactMap { nonempty($0) }
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 7) {
                Text(title).font(.callout.weight(.semibold)).accessibilityAddTraits(.isHeader)
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•").foregroundStyle(palette.muted).accessibilityHidden(true)
                        Text(item).lineSpacing(2).frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
    }

    private func hasContent(_ summary: PostingSummary) -> Bool {
        (summary.requiredQualifications + summary.responsibilities + summary.preferredQualifications + summary.workConditions)
            .contains { nonempty($0) != nil }
    }
    private func nonempty(_ value: String?) -> String? {
        guard let value = value?.trimmingCharacters(in: .whitespacesAndNewlines), !value.isEmpty else { return nil }
        return value
    }
    private func keywordList(_ values: [String]) -> String? { values.isEmpty ? nil : values.joined(separator: ", ") }

    private func factRows(_ entries: [(String, String?)]) -> some View {
        let values = entries.compactMap { label, value in nonempty(value).map { (label, $0) } }
        return Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 6) {
            ForEach(values, id: \.0) { label, value in
                GridRow(alignment: .firstTextBaseline) {
                    Text(label).foregroundStyle(palette.muted).fixedSize(horizontal: true, vertical: false)
                    Text(value)
                        .foregroundStyle(.primary)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .accessibilityElement(children: .combine)
            }
        }.font(.callout)
    }
}

struct PostingPaneCloseButton: View {
    let close: () -> Void

    var body: some View {
        Button("Close Posting Details", systemImage: "xmark", action: close)
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .keyboardShortcut(.escape, modifiers: [])
            .help("Close Posting Details (Esc)")
    }
}
