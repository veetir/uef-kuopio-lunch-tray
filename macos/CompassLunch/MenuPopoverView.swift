import AppKit
import SwiftUI

@MainActor
final class PanelState: ObservableObject {
    @Published var isShowingSettings = false
    // Drives the open/close animation: the glass background materializes
    // while the window itself stays fully opaque.
    @Published var isPresented = false
    // Set by the number-key shortcut just before it changes restaurant, so
    // the view can show a jump instead of a sideways step.
    var nextSwitchIsJump = false
}

struct MenuPopoverView: View {
    @EnvironmentObject private var appModel: AppModel
    @EnvironmentObject private var panelState: PanelState
    @State private var expandedMealID: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var lastRestaurantIndex: Int?
    @State private var switchOffset: CGFloat = 0
    @State private var switchOpacity: Double = 1
    @State private var switchScale: CGFloat = 1
    @State private var previousArrowNudge: CGFloat = 0
    @State private var nextArrowNudge: CGFloat = 0
    // Set when an arrow button was clicked: the button's own press-down
    // effect is the feedback then, so the sideways nudge is skipped.
    @State private var switchedByArrowClick = false
    @State private var lastSwitchState: SwitchState?
    // Springs behind the small "nope" sway of the empty-menu icon.
    @StateObject private var cutleryWiggle = CutleryWiggle()

    var body: some View {
        Group {
            if appModel.hasCompletedSetup {
                VStack(spacing: 0) {
                    header
                    Divider()
                    content
                }
                .transition(.opacity)
            } else {
                SetupView()
                    .transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.25), value: appModel.hasCompletedSetup)
        .opacity(panelState.isPresented ? 1 : 0)
        .frame(width: 440, height: 560)
        .background {
            if panelState.isPresented {
                LunchTrayPanelBackground(cornerRadius: 12)
                    .transition(.opacity)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .lunchTrayAppearance(accent: appModel.accent)
        .onChange(of: switchState) { state in
            let previous = lastSwitchState
            lastSwitchState = state
            guard let previous, previous.restaurantCode != state.restaurantCode else {
                return
            }
            expandedMealID = nil
            animateRestaurantSwitch(
                to: appModel.selectedRestaurantIndex,
                betweenEmptyMenus: previous.showsNoMenu && state.showsNoMenu,
                landsOnEmptyMenu: state.showsNoMenu
            )
        }
        .onAppear {
            lastRestaurantIndex = appModel.selectedRestaurantIndex
            lastSwitchState = switchState
        }
    }

    private struct SwitchState: Equatable {
        let restaurantCode: String
        let showsNoMenu: Bool
    }

    private var switchState: SwitchState {
        SwitchState(
            restaurantCode: appModel.selectedRestaurantCode,
            showsNoMenu: showsNoMenu
        )
    }

    // True when the panel shows the plain "no menu" message, so switching
    // between two such restaurants changes nothing below the date line.
    private var showsNoMenu: Bool {
        guard let snapshot = appModel.snapshot,
              appModel.activeClosure == nil,
              appModel.errorMessage == nil,
              snapshot.effectiveServiceStatus != .unknown
        else { return false }
        return snapshot.menu?.groupsWithItems.isEmpty ?? true
    }

    private var restaurantSwitchEffect: RestaurantSwitchEffect {
        RestaurantSwitchEffect(
            offset: switchOffset,
            opacity: switchOpacity,
            scale: switchScale
        )
    }

    // Gives feedback for every way of switching restaurant. Steps (arrow
    // buttons and keys, swipes) slide the menu in from the direction of
    // travel and nudge the matching arrow. Number-key jumps have no
    // direction, so the menu does a quick crossfade instead.
    private func animateRestaurantSwitch(
        to index: Int,
        betweenEmptyMenus: Bool,
        landsOnEmptyMenu: Bool
    ) {
        let count = max(appModel.restaurants.count, 1)
        let isJump = panelState.nextSwitchIsJump
        panelState.nextSwitchIsJump = false
        let nudgesArrow = !reduceMotion && !switchedByArrowClick
        switchedByArrowClick = false
        let previous = lastRestaurantIndex ?? index
        lastRestaurantIndex = index
        guard previous != index else { return }

        // Both restaurants show the same message, so sliding it would
        // suggest a change that did not happen. The icon shakes instead,
        // and the arrow still nudges for keyboard and swipe switches.
        let forward = (index - previous + count) % count <= count / 2
        if betweenEmptyMenus {
            if !reduceMotion {
                cutleryWiggle.push(towards: forward ? 1 : -1)
            }
            if nudgesArrow && !isJump {
                nudgeArrow(forward: forward)
            }
            return
        }

        // Arriving at "no lunch" from a real menu: the message slides in as
        // usual and the fork says no once it has settled a little.
        if landsOnEmptyMenu && !reduceMotion {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
                cutleryWiggle.push(towards: forward ? 1 : -1)
            }
        }

        if isJump {
            var start = Transaction()
            start.disablesAnimations = true
            withTransaction(start) {
                switchOpacity = 0.15
                switchOffset = 0
                switchScale = reduceMotion ? 1 : 0.985
            }
            DispatchQueue.main.async {
                withAnimation(.easeOut(duration: 0.18)) {
                    switchOpacity = 1
                    switchScale = 1
                }
            }
            return
        }

        let direction: CGFloat = forward ? 1 : -1

        var start = Transaction()
        start.disablesAnimations = true
        withTransaction(start) {
            switchOpacity = 0.35
            switchOffset = reduceMotion ? 0 : direction * 16
            if nudgesArrow {
                if forward {
                    nextArrowNudge = 4
                } else {
                    previousArrowNudge = -4
                }
            }
        }
        DispatchQueue.main.async {
            withAnimation(.spring(response: 0.28, dampingFraction: 0.82)) {
                switchOpacity = 1
                switchOffset = 0
                previousArrowNudge = 0
                nextArrowNudge = 0
            }
        }
    }

    private func nudgeArrow(forward: Bool) {
        var start = Transaction()
        start.disablesAnimations = true
        withTransaction(start) {
            if forward {
                nextArrowNudge = 4
            } else {
                previousArrowNudge = -4
            }
        }
        DispatchQueue.main.async {
            withAnimation(.spring(response: 0.28, dampingFraction: 0.82)) {
                previousArrowNudge = 0
                nextArrowNudge = 0
            }
        }
    }

    private var header: some View {
        headerLayers
            .animation(.easeOut(duration: 0.2), value: panelState.isShowingSettings)
    }

    private var headerLayers: some View {
        ZStack {
            settingsHeader
                .opacity(panelState.isShowingSettings ? 1 : 0)
                .allowsHitTesting(panelState.isShowingSettings)
                .accessibilityHidden(!panelState.isShowingSettings)

            menuHeader
                .opacity(panelState.isShowingSettings ? 0 : 1)
                .allowsHitTesting(!panelState.isShowingSettings)
                .accessibilityHidden(panelState.isShowingSettings)
        }
    }

    /// Where the open restaurant sits in the list: page dots, each one a
    /// button that jumps to its restaurant.
    private var restaurantIndex: some View {
        let index = appModel.selectedRestaurantIndex
        let count = appModel.restaurants.count
        return HStack(spacing: 0) {
            PageDots(count: count, index: index) { page in
                guard page != index, appModel.restaurants.indices.contains(page) else { return }
                // A jump, like the number keys: no arrow nudge.
                panelState.nextSwitchIsJump = true
                appModel.selectedRestaurantCode = appModel.restaurants[page].id
            }
            if MockMenus.isEnabled {
                Text("  TEST")
                    .font(LunchTrayFont.caption)
                    .foregroundStyle(Color(nsColor: .systemOrange))
            }
        }
        .frame(height: 14)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: index)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(localized("Restaurant \(index + 1) of \(count)", "Ravintola \(index + 1)/\(count)"))
    }

    private var menuHeader: some View {
        ZStack {
            VStack(spacing: 1) {
                Text(appModel.selectedRestaurant.name)
                    .font(LunchTrayFont.title)
                    .lineLimit(1)
                restaurantIndex
            }
            .overlay(alignment: .trailing) {
                if appModel.isLoading {
                    ProgressView()
                        .controlSize(.small)
                        .offset(x: 18)
                        .accessibilityLabel(localized("Updating", "Päivitetään"))
                }
            }

            HStack(spacing: 8) {
                Button {
                    switchedByArrowClick = true
                    appModel.selectPreviousRestaurant()
                } label: {
                    Image(systemName: "chevron.left")
                        .frame(width: 24, height: 24)
                        .offset(x: previousArrowNudge)
                }
                .buttonStyle(LunchTrayIconButtonStyle())
                .foregroundStyle(appModel.accent.color)
                // No tooltip: the arrows say what they do. VoiceOver still
                // gets the name.
                .accessibilityLabel(localized("Previous restaurant", "Edellinen ravintola"))

                // Both arrows on the left, as in the Windows app.
                Button {
                    switchedByArrowClick = true
                    appModel.selectNextRestaurant()
                } label: {
                    Image(systemName: "chevron.right")
                        .frame(width: 24, height: 24)
                        .offset(x: nextArrowNudge)
                }
                .buttonStyle(LunchTrayIconButtonStyle())
                .foregroundStyle(appModel.accent.color)
                .accessibilityLabel(localized("Next restaurant", "Seuraava ravintola"))

                Spacer()

                Button {
                    Task {
                        await appModel.refresh()
                    }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(LunchTrayIconButtonStyle())
                .foregroundStyle(appModel.accent.color)
                .help(localized("Refresh", "Päivitä"))
                .disabled(
                    appModel.isLoading ||
                    !appModel.canRefreshSelectedRestaurant
                )

                Button {
                    appModel.openRestaurantPage()
                } label: {
                    Image(systemName: "arrow.up.right.square")
                }
                .buttonStyle(LunchTrayIconButtonStyle())
                .foregroundStyle(appModel.accent.color)
                .help(localized("Restaurant website", "Ravintolan sivu"))
                .disabled(
                    appModel.snapshot?.restaurantURL == nil
                        && appModel.selectedRestaurant.pageURL == nil
                )

                Button {
                    panelState.isShowingSettings = true
                } label: {
                    Image(systemName: "gearshape")
                }
                .buttonStyle(LunchTrayIconButtonStyle())
                .foregroundStyle(appModel.accent.color)
                .help(localized("Settings", "Asetukset"))
            }
        }
        .frame(height: 29)
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
    }

    private var settingsHeader: some View {
        ZStack {
            Text(localized("Settings", "Asetukset"))
                .font(LunchTrayFont.title)

            HStack {
                Spacer()

                Button {
                    panelState.isShowingSettings = false
                } label: {
                    Image(systemName: "gearshape")
                }
                .buttonStyle(LunchTrayIconButtonStyle())
                .foregroundStyle(appModel.accent.color)
                .help(localized("Back to lunch menu", "Takaisin ruokalistaan"))
            }
        }
        .frame(height: 29)
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
    }

    private var content: some View {
        // Settings crossfade over the menu and settle in with a small
        // vertical drop. Scaling is avoided on purpose: it moved the left and
        // right edges and read as a sideways shift of the content.
        ZStack {
            EmbeddedSettingsView()
                .opacity(panelState.isShowingSettings ? 1 : 0)
                .offset(
                    y: panelState.isShowingSettings || reduceMotion ? 0 : -6
                )
                .allowsHitTesting(panelState.isShowingSettings)
                .accessibilityHidden(!panelState.isShowingSettings)

            menuContent
                .opacity(panelState.isShowingSettings ? 0 : 1)
                .allowsHitTesting(!panelState.isShowingSettings)
                .accessibilityHidden(panelState.isShowingSettings)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(.easeOut(duration: 0.2), value: panelState.isShowingSettings)
    }

    @ViewBuilder
    private var menuContent: some View {
        if let snapshot = appModel.snapshot {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 22) {
                    if let closure = appModel.activeClosure {
                        ClosureNoticeView(
                            closure: closure,
                            language: appModel.language,
                            referenceYear: Int(snapshot.menu?.date.prefix(4) ?? "")
                                ?? LocalDate.today().year
                        )
                        .modifier(restaurantSwitchEffect)
                    } else {
                        // The date line is the same for every restaurant, so it
                        // stays still while the menu below it switches.
                        menuMetadata(snapshot)

                        Group {
                        if let message = appModel.errorMessage {
                            StatusMessage(
                                text: message,
                                systemImage: "wifi.exclamationmark"
                            )
                        }

                        if snapshot.effectiveServiceStatus == .unknown {
                            EmptyStateView(
                                title: localized(
                                    "Menu unavailable",
                                    "Ruokalistaa ei saatavilla"
                                ),
                                description: localized(
                                    "Try refreshing the menu.",
                                    "Yritä päivittää ruokalista."
                                ),
                                systemImage: "exclamationmark.triangle"
                            )
                            .frame(maxWidth: .infinity)
                            .padding(.top, 45)
                        } else if let menu = snapshot.menu, !menu.offers.isEmpty {
                            LunchOffersView(offers: menu.offers)
                        }

                        if snapshot.effectiveServiceStatus != .unknown,
                           let menu = snapshot.menu,
                           !menu.groupsWithItems.isEmpty {
                            ForEach(menu.groupsWithItemsByDescendingPrice { group in
                                appModel.displayPrice(for: group)
                            }) { group in
                                MenuGroupView(
                                    group: group,
                                    isOnlyGroup: menu.groupsWithItems.count == 1,
                                    priceText: appModel.displayPrice(for: group),
                                    showAllergens: appModel.showAllergens,
                                    layout: appModel.lunchLayout,
                                    expandedMealID: $expandedMealID
                                )
                                .background(MenuItemScrollAnchor())
                            }
                        } else if snapshot.effectiveServiceStatus != .unknown {
                            EmptyStateView(
                                title: localized("No lunch", "Ei lounasta"),
                                description: localized(
                                    "No menu was published for this restaurant.",
                                    "Ravintolalle ei ole julkaistu ruokalistaa."
                                ),
                                systemImage: "fork.knife",
                                wiggle: cutleryWiggle
                            )
                            .frame(maxWidth: .infinity)
                            .padding(.top, 45)
                        }
                        }
                        .modifier(restaurantSwitchEffect)
                    }
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 17)
                .background(MenuScrollViewMarker())
            }
        } else if appModel.isLoading {
            VStack(spacing: 12) {
                ProgressView()
                Text(localized("Loading today’s menu…", "Ladataan päivän ruokalistaa…"))
                    .foregroundStyle(Color.secondaryText)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let closure = appModel.activeClosure {
            ClosureNoticeView(
                closure: closure,
                language: appModel.language,
                referenceYear: LocalDate.today().year
            )
            .padding(16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        } else {
            EmptyStateView(
                title: localized("Menu unavailable", "Ruokalistaa ei saatavilla"),
                description: appModel.errorMessage ?? localized(
                    "Try refreshing the menu.",
                    "Yritä päivittää ruokalista."
                ),
                systemImage: "exclamationmark.triangle"
            )
        }
    }

    private func menuMetadata(_ snapshot: MenuSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            if let menu = snapshot.menu {
                TimelineView(.periodic(from: .now, by: 60)) { context in
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        menuDateText(menu.date, at: context.date)
                            .lineLimit(1)
                        Spacer(minLength: 0)
                        if let hours = hoursText(menu, at: context.date) {
                            HoursPeekLabel(
                                text: hours.text,
                                range: hours.canPeek ? hoursRange(menu) : nil,
                                restaurantCode: appModel.selectedRestaurantCode
                            )
                        }
                    }
                    .font(LunchTrayFont.body)
                }
            }
        }
    }

    private func localized(_ english: String, _ finnish: String) -> String {
        appModel.language == .fi ? finnish : english
    }

    // A short "Today" label when the menu is for today in Helsinki, so the
    // date still confirms the menu is current. Any other date is spelled out
    // in orange because that is when the user needs to notice it.
    private func menuDateText(_ menuDate: String, at now: Date) -> Text {
        let input = DateFormatter()
        input.calendar = Calendar(identifier: .gregorian)
        input.locale = Locale(identifier: "en_US_POSIX")
        input.timeZone = TimeZone(identifier: "Europe/Helsinki")
        input.dateFormat = "yyyy-MM-dd"

        guard input.string(from: now) == menuDate,
              let parsed = input.date(from: menuDate)
        else {
            return Text(displayDate(menuDate))
                .fontWeight(.semibold)
                .foregroundColor(.warningText)
        }

        let output = DateFormatter()
        output.calendar = Calendar(identifier: .gregorian)
        output.timeZone = TimeZone(identifier: "Europe/Helsinki")
        if appModel.language == .fi {
            output.locale = Locale(identifier: "fi_FI")
            output.dateFormat = "EEE d.M."
        } else {
            output.locale = Locale(identifier: "en_FI")
            output.dateFormat = "EEE d MMM"
        }
        return Text(localized("Today", "Tänään"))
            .fontWeight(.semibold)
            .foregroundColor(Color(nsColor: .labelColor))
            + Text(" " + output.string(from: parsed))
            .foregroundColor(.secondaryText)
    }

    /// The published hours, styled like the status they replace, for
    /// peeking.
    private func hoursRange(_ menu: LunchMenu) -> Text {
        Text(menu.lunchTime.normalizedWhitespace)
            .fontWeight(.medium)
            .foregroundColor(Color(nsColor: .labelColor))
    }

    // Opening hours: in the text colour while lunch is on, grey once it is
    // over, and italic when closing soon. (Fading the grey further for
    // "closed" would drop below AA contrast at this size.) canPeek is true
    // when a status such as "Opens 10:30" stands in for the published hours,
    // so clicking it can show them.
    private func hoursText(_ menu: LunchMenu, at date: Date) -> (text: Text, canPeek: Bool)? {
        let hours = menu.lunchTime.normalizedWhitespace
        guard !hours.isEmpty else { return nil }

        let status = OpeningHoursClock.status(for: hours, at: date)
        // The status format says what the hours mean right now, for today's
        // menu; other days, and hours that don't read as a range, keep the
        // published text.
        var shown = hours
        if appModel.hoursFormat == .status,
           isToday(menu.date, at: date),
           let text = OpeningHoursClock.statusText(for: hours, at: date, language: appModel.language) {
            shown = text
        }
        // Medium weight keeps the hours easy to find.
        var hoursText = Text(shown).fontWeight(.medium).foregroundColor(
            status == .closed ? .secondaryText : Color(nsColor: .labelColor)
        )
        if status == .closingSoon {
            hoursText = hoursText.italic()
        }
        return (hoursText, shown != hours)
    }

    private func isToday(_ menuDate: String, at now: Date) -> Bool {
        let formatter = DateFormatter()
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(identifier: "Europe/Helsinki")
        formatter.dateFormat = "yyyy-MM-dd"
        return formatter.string(from: now) == menuDate
    }

    private func displayDate(_ date: String) -> String {
        let input = DateFormatter()
        input.calendar = Calendar(identifier: .gregorian)
        input.locale = Locale(identifier: "en_US_POSIX")
        input.dateFormat = "yyyy-MM-dd"

        guard let parsed = input.date(from: date) else {
            return date
        }

        let output = DateFormatter()
        output.locale = Locale(identifier: appModel.language == .fi ? "fi_FI" : "en_FI")
        output.dateStyle = .full
        return output.string(from: parsed)
    }
}

struct MenuScrollViewMarker: NSViewRepresentable {
    func makeNSView(context: Context) -> MenuScrollViewMarkerView {
        MenuScrollViewMarkerView()
    }

    func updateNSView(_ nsView: MenuScrollViewMarkerView, context: Context) {}
}

// Also keeps the menu's scroll bar floating over the content. With a mouse
// connected macOS uses legacy scroll bars, which take up width, so expanding
// a meal's details made everything jump sideways the moment the menu became
// scrollable.
final class MenuScrollViewMarkerView: NSView {
    private var styleObserver: NSObjectProtocol?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        useOverlayScroller()
        guard styleObserver == nil else { return }
        styleObserver = NotificationCenter.default.addObserver(
            forName: NSScroller.preferredScrollerStyleDidChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            // The scroll view applies the new system style itself first.
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.useOverlayScroller() }
            }
        }
    }

    deinit {
        if let styleObserver {
            NotificationCenter.default.removeObserver(styleObserver)
        }
    }

    private func useOverlayScroller() {
        guard let scrollView = enclosingScrollView,
              scrollView.scrollerStyle != .overlay
        else { return }
        scrollView.scrollerStyle = .overlay
    }
}

struct MenuItemScrollAnchor: NSViewRepresentable {
    func makeNSView(context: Context) -> MenuItemScrollAnchorView {
        MenuItemScrollAnchorView()
    }

    func updateNSView(_ nsView: MenuItemScrollAnchorView, context: Context) {}
}

final class MenuItemScrollAnchorView: NSView {}

private struct MenuGroupView: View {
    @EnvironmentObject private var appModel: AppModel

    let group: LunchGroup
    let isOnlyGroup: Bool
    let priceText: String
    let showAllergens: Bool
    let layout: LunchLayout
    @Binding var expandedMealID: String?

    @ViewBuilder
    var body: some View {
        switch layout {
        case .legacy:
            legacyView
        case .standard:
            standardView
        case .compact:
            compactView
        }
    }

    private var legacyView: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !category.isEmpty || !priceText.isEmpty {
                VStack(alignment: .leading, spacing: 3) {
                    if !category.isEmpty {
                        Text(category)
                            .font(LunchTrayFont.bodyStrong)
                    }
                    if !priceText.isEmpty {
                        Text(priceText)
                            .font(LunchTrayFont.small)
                            .foregroundStyle(Color.secondaryText)
                            .monospacedDigit()
                            .textSelection(.enabled)
                    }
                }
            }

            componentRows(compact: false)
        }
    }

    private var standardView: some View {
        VStack(alignment: .leading, spacing: 9) {
            priceHeader(font: LunchTrayFont.bodyStrong)
            componentRows(compact: false)
                .padding(.leading, usesPriceIndent ? 8 : 0)
            if !category.isEmpty {
                Text(category)
                    .font(LunchTrayFont.detail)
                    .foregroundStyle(Color.secondaryText)
                    .padding(.leading, usesPriceIndent ? 8 : 0)
            }
        }
    }

    private var compactView: some View {
        VStack(alignment: .leading, spacing: 5) {
            priceHeader(font: LunchTrayFont.smallStrong)
            componentRows(compact: true)
                .padding(.leading, usesPriceIndent ? 8 : 0)
        }
    }

    @ViewBuilder
    private func priceHeader(font: Font) -> some View {
        if !priceText.isEmpty {
            Text(priceText)
                .font(font)
                .monospacedDigit()
                .textSelection(.enabled)
        }
    }

    @ViewBuilder
    private func componentRows(compact: Bool) -> some View {
        // Tight rows: each already has its own padding, and the gap between
        // groups is what separates meals.
        VStack(alignment: .leading, spacing: compact ? 0 : 2) {
        ForEach(Array(group.components.enumerated()), id: \.offset) { index, component in
            mealRow(
                component: component,
                detail: group.detail(at: index),
                rowID: "\(group.id)-\(index)",
                compact: compact,
                isSide: group.isSide(at: index, isOnlyGroup: isOnlyGroup)
            )
        }
        }
    }

    private func mealRow(
        component: String,
        detail: RecipeDetail?,
        rowID: String,
        compact: Bool,
        isSide: Bool
    ) -> some View {
        let parts = ComponentParts(component)
        let mealHighlighted = appModel.mealIsHighlighted(parts.name)
        let ingredientHighlighted = appModel.ingredientsAreHighlighted(
            name: parts.name,
            ingredients: detail?.ingredients
        )
        let isExpanded = detail != nil && expandedMealID == rowID

        return VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .top, spacing: 7) {
                mealText(parts: parts, compact: compact, isSide: isSide)

                Spacer(minLength: 4)

                if mealHighlighted {
                    Image(systemName: "star.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(.primary)
                        .help(localized("Highlighted meal", "Korostettu ruoka"))
                }

                if let detail, detail.hasDisplayContent {
                    Button {
                        expandedMealID = isExpanded ? nil : rowID
                    } label: {
                        Image(
                            systemName: isExpanded
                                ? "info.circle.fill"
                                : "info.circle"
                        )
                    }
                    .buttonStyle(LunchTrayIconButtonStyle())
                    .foregroundStyle(Color.secondaryText)
                    // The 24 pt click target overhangs the row instead of
                    // making rows with details taller than rows without.
                    .padding(.vertical, -4)
                    .help(
                        localized(
                            isExpanded ? "Hide details" : "Show ingredients",
                            isExpanded ? "Piilota tiedot" : "Näytä ainesosat"
                        )
                    )
                }
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
            // A dish with a highlighted ingredient gets a tint in the
            // highlight colour. A starred meal only gets its star.
            .background {
                if ingredientHighlighted {
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(appModel.highlightColor.fill)
                }
            }
            .contentShape(Rectangle())
            .contextMenu {
                Button(
                    appModel.hasExactMealHighlight(parts.name)
                        ? localized(
                            "Remove meal highlight",
                            "Poista ruoan korostus"
                        )
                        : localized("Highlight meal", "Korosta ruoka")
                ) {
                    appModel.toggleMealHighlight(parts.name)
                }
            }

            if isExpanded, let detail {
                RecipeDetailView(
                    detail: detail,
                    startsExpanded: !TextHighlight.matchingRanges(
                        in: detail.ingredients,
                        highlights: appModel.highlightedIngredients
                    ).isEmpty
                )
                .padding(.leading, 6)
            }
        }
        // Sides sit indented under their main dish, so the mains line up
        // on their own and are what the eye lands on.
        .padding(.leading, isSide ? sideIndent : 0)
    }

    private var sideIndent: CGFloat { 12 }

    @ViewBuilder
    private func mealText(parts: ComponentParts, compact: Bool, isSide: Bool) -> some View {
        // Main dishes a step heavier, sides in the secondary grey. Medium
        // rather than semibold: the price headings are semibold at the same
        // size and should stay the strongest line.
        let weight: Font.Weight = isSide ? .regular : .medium
        let color: Color = isSide ? .secondaryText : .primary
        if compact, showAllergens, !parts.diets.isEmpty {
            (
                parts.nameText(showingDiets: showAllergens, dietColor: .secondaryText)
                    .foregroundColor(color)
                + Text("  \(parts.diets)")
                    .foregroundColor(.secondaryText)
            )
            .font(LunchTrayFont.small.weight(weight))
            .lineSpacing(1)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
        } else {
            VStack(alignment: .leading, spacing: 3) {
                parts.nameText(showingDiets: showAllergens, dietColor: .secondaryText)
                    .font(LunchTrayFont.body.weight(weight))
                    .foregroundStyle(color)
                    .lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                if showAllergens, !parts.diets.isEmpty {
                    Text(parts.diets)
                        .font(LunchTrayFont.detail)
                        .foregroundStyle(Color.secondaryText)
                        .textSelection(.enabled)
                }
            }
        }
    }

    private var category: String {
        group.name
    }

    private var usesPriceIndent: Bool {
        layout != .legacy && !priceText.isEmpty
    }

    private func localized(_ english: String, _ finnish: String) -> String {
        appModel.language == .fi ? finnish : english
    }
}

private struct LunchOffersView: View {
    @EnvironmentObject private var appModel: AppModel

    let offers: [LunchOffer]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(offers) { offer in
                VStack(alignment: .leading, spacing: 3) {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        let priceText = appModel.displayPrice(for: offer)
                        if !priceText.isEmpty {
                            Text(priceText)
                                .font(LunchTrayFont.bodyStrong)
                                .monospacedDigit()
                        }
                        Text(offer.label)
                            .font(LunchTrayFont.body)
                    }
                    if let description = offer.description,
                       !description.normalizedWhitespace.isEmpty {
                        Text(description)
                            .font(LunchTrayFont.detail)
                            .foregroundStyle(Color.secondaryText)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }
}

/// A dish's details, arranged as in the iOS app: the macros first, as they
/// are always short, then the ingredients cut to a few lines with Show
/// all, then CO₂e.
private struct RecipeDetailView: View {
    @EnvironmentObject private var appModel: AppModel

    let detail: RecipeDetail
    @State private var showsAllIngredients: Bool
    private let collapsedLines = 4

    /// A list that mentions a highlighted ingredient starts in full, so the
    /// word that tinted the row is never hidden behind Show all.
    init(detail: RecipeDetail, startsExpanded: Bool) {
        self.detail = detail
        _showsAllIngredients = State(initialValue: startsExpanded)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !macros.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    sectionLabel(localized("Nutrition per 100 g", "Ravintoarvot / 100 g"))
                    HStack(alignment: .top, spacing: 8) {
                        ForEach(macros, id: \.label) { macro in
                            VStack(alignment: .leading, spacing: 1) {
                                Text(macro.value)
                                    .font(LunchTrayFont.smallStrong)
                                    .monospacedDigit()
                                    .foregroundStyle(.primary)
                                Text(macro.label)
                                    .font(LunchTrayFont.caption)
                                    .foregroundStyle(Color.secondaryText)
                            }
                            .lineLimit(1)
                            .fixedSize()
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .accessibilityElement(children: .combine)
                        }
                    }
                    .textSelection(.enabled)
                }
            }

            if !detail.ingredients.isEmpty {
                VStack(alignment: .leading, spacing: 3) {
                    sectionLabel(localized("Ingredients", "Ainesosat"))
                    // Whether the list is cut is decided while laying out,
                    // so Show all never pops in a frame after the details.
                    CollapsedTextLayout(spacing: 3) {
                        ingredientsText
                            .fixedSize(horizontal: false, vertical: true)
                            .hidden()
                            .accessibilityHidden(true)
                        ingredientsText
                            .lineLimit(showsAllIngredients ? nil : collapsedLines)
                            .textSelection(.enabled)
                        Button(localized("Show all", "Näytä kaikki")) {
                            showsAllIngredients = true
                        }
                        .buttonStyle(.link)
                        .font(LunchTrayFont.detail.weight(.semibold))
                        .fixedSize()
                        // Zero minimums let the layout shrink it to nothing.
                        .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity, alignment: .topLeading)
                        .clipped()
                        .opacity(showsAllIngredients ? 0 : 1)
                        .accessibilityHidden(showsAllIngredients)
                    }
                }
            }

            if appModel.showCarbonEmissions,
               let co2 = detail.co2KilogramsPer100Grams {
                detailRow(
                    label: "CO₂e",
                    value: String(format: "%.2f kg / 100 g", co2)
                )
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(.quaternary, in: RoundedRectangle(cornerRadius: 7))
    }

    private var ingredientsText: some View {
        highlightedIngredientText
            .font(LunchTrayFont.detail)
            .foregroundStyle(Color.secondaryText)
    }

    private func sectionLabel(_ text: String) -> some View {
        Text(text)
            .font(LunchTrayFont.label)
            .foregroundStyle(.primary)
    }

    @ViewBuilder
    private func detailRow(label: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(LunchTrayFont.label)
                .foregroundStyle(.primary)
            Text(value)
                .font(LunchTrayFont.detail)
                .foregroundStyle(Color.secondaryText)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private struct Macro {
        let value: String
        let label: String
    }

    /// Energy and the three macronutrients, as in the iOS app. Values the
    /// restaurant doesn't give are left out.
    private var macros: [Macro] {
        let wanted = [
            ("EnergyKcal", "kcal", "kcal"),
            ("Protein", localized("protein", "proteiini"), "g"),
            ("Carbohydrates", localized("carbs", "hiilihydraatit"), "g"),
            ("Fat", localized("fat", "rasva"), "g")
        ]
        return wanted.compactMap { key, label, unit in
            guard let value = detail.nutrition.first(where: { $0.name == key }) else { return nil }
            let number = value.amount.formatted(
                .number.precision(.fractionLength(0...1))
                    .locale(Locale(identifier: appModel.language == .fi ? "fi_FI" : "en_FI"))
            )
            // kcal is the column's label, so the number stands alone.
            return Macro(value: unit == "kcal" ? number : "\(number) \(unit)", label: label)
        }
    }

    private var highlightedIngredientText: Text {
        let ingredients = detail.ingredients
        let ranges = TextHighlight.matchingRanges(
            in: ingredients,
            highlights: appModel.highlightedIngredients
        )
        guard !ranges.isEmpty else { return Text(ingredients) }

        var result = Text("")
        var cursor = ingredients.startIndex
        for range in ranges {
            result = result + Text(String(ingredients[cursor..<range.lowerBound]))
            result = result + Text(String(ingredients[range])).underline()
            cursor = range.upperBound
        }
        return result + Text(String(ingredients[cursor...]))
    }

    private func localized(_ english: String, _ finnish: String) -> String {
        appModel.language == .fi ? finnish : english
    }
}

private struct StatusMessage: View {
    let text: String
    let systemImage: String

    var body: some View {
        Label(text, systemImage: systemImage)
            .font(LunchTrayFont.detail)
            .foregroundStyle(.primary)
            .padding(9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
    }
}

private struct ClosureNoticeView: View {
    let closure: SeasonalClosure
    let language: AppLanguage
    let referenceYear: Int

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: "calendar.badge.exclamationmark")
                .foregroundStyle(closureColor)

            Text(
                closure.noticeText(
                    language: language,
                    referenceYear: referenceYear
                )
            )
            .font(LunchTrayFont.smallStrong)
            .foregroundStyle(.primary)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            closureColor.opacity(0.11),
            in: RoundedRectangle(cornerRadius: 9)
        )
        .overlay {
            RoundedRectangle(cornerRadius: 9)
                .stroke(closureColor.opacity(0.2), lineWidth: 1)
        }
    }

    private var closureColor: Color {
        .warningText
    }
}

private struct EmptyStateView: View {
    let title: String
    let description: String
    let systemImage: String
    var wiggle: CutleryWiggle?

    var body: some View {
        VStack(spacing: 10) {
            icon
                .font(.system(size: 30))
                .foregroundStyle(Color.secondaryText)
            Text(title)
                .font(LunchTrayFont.bodyStrong)
            Text(description)
                .font(LunchTrayFont.detail)
                .foregroundStyle(Color.secondaryText)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 280)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(24)
    }

    @ViewBuilder
    private var icon: some View {
        if systemImage == "fork.knife", let wiggle {
            SwayingCutlery(wiggle: wiggle)
        } else {
            Image(systemName: systemImage)
        }
    }
}

// The fork and knife drawn as two pieces of the same symbol, split at the
// gap between them. The fork wags "no" at the knife, and the knife leans back
// a little while it takes the news in. Kept as its own view so the per-frame
// updates redraw only the icon.
private struct SwayingCutlery: View {
    @ObservedObject var wiggle: CutleryWiggle

    // Measured from the rendered symbol: the empty column between the two
    // utensils sits at about 54 % of its width.
    private let gap: CGFloat = 0.54

    var body: some View {
        ZStack {
            Image(systemName: "fork.knife")
                .mask(SymbolSlice(range: 0...gap))
                .modifier(TiltEffect(
                    degrees: wiggle.forkAngle,
                    shift: wiggle.forkAngle * 0.12,
                    pivotX: 0.27
                ))
            Image(systemName: "fork.knife")
                .mask(SymbolSlice(range: gap...1))
                .modifier(TiltEffect(
                    degrees: wiggle.knifeLean * 5,
                    shift: wiggle.knifeLean * 1.5,
                    pivotX: 0.77
                ))
        }
    }
}

// The part of a view between two fractions of its width.
private struct SymbolSlice: Shape {
    let range: ClosedRange<CGFloat>

    func path(in rect: CGRect) -> Path {
        Path(CGRect(
            x: rect.minX + rect.width * range.lowerBound,
            y: rect.minY,
            width: rect.width * (range.upperBound - range.lowerBound),
            height: rect.height
        ))
    }
}

// Tilts a piece about the middle of its base and moves it sideways.
private struct TiltEffect: GeometryEffect {
    let degrees: CGFloat
    let shift: CGFloat
    let pivotX: CGFloat

    func effectValue(size: CGSize) -> ProjectionTransform {
        let pivot = CGPoint(x: size.width * pivotX, y: size.height)
        let transform = CGAffineTransform(translationX: pivot.x, y: pivot.y)
            .rotated(by: degrees * .pi / 180)
            .translatedBy(x: -pivot.x, y: -pivot.y)
            .concatenating(CGAffineTransform(translationX: shift, y: 0))
        return ProjectionTransform(transform)
    }
}

// The fork hangs on a lightly damped spring, so a push becomes a few
// fading wags. Each push adds speed instead of restarting an animation and
// weakens as the fork is already tilted, so rapid switching keeps one
// continuous, bounded wag. The knife eases back while the fork is busy and
// returns slowly once it has been still for a moment.
@MainActor
final class CutleryWiggle: ObservableObject {
    @Published private(set) var forkAngle: CGFloat = 0
    @Published private(set) var knifeLean: CGFloat = 0

    private var forkVelocity: CGFloat = 0
    private var leanUntil: CFTimeInterval = 0
    private var timer: Timer?
    private var lastTick: CFTimeInterval = 0

    private let frequency: CGFloat = 2 * .pi * 4.5
    private let damping: CGFloat = 0.28
    private let pushSpeed: CGFloat = 190 // degrees per second
    private let maxAngle: CGFloat = 9
    private let leanIn: CGFloat = 0.08   // seconds
    private let leanOut: CGFloat = 0.25  // seconds

    func push(towards direction: CGFloat) {
        let room = max(0.15, 1 - abs(forkAngle) / maxAngle)
        forkVelocity += direction * pushSpeed * room
        forkVelocity = min(max(forkVelocity, -270), 270)
        leanUntil = CACurrentMediaTime() + 0.35
        startIfNeeded()
    }

    private func startIfNeeded() {
        guard timer == nil else { return }
        lastTick = CACurrentMediaTime()
        let timer = Timer(timeInterval: 1.0 / 120, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func tick() {
        let now = CACurrentMediaTime()
        let elapsed = CGFloat(min(now - lastTick, 0.05))
        lastTick = now

        var angle = forkAngle, velocity = forkVelocity
        var remaining = elapsed
        while remaining > 0 {
            let dt = min(remaining, 1.0 / 240)
            remaining -= dt
            velocity += (-frequency * frequency * angle
                         - 2 * damping * frequency * velocity) * dt
            angle += velocity * dt
        }

        let leaning = now < leanUntil
        let target: CGFloat = leaning ? 1 : 0
        let rate = leaning ? leanIn : leanOut
        var lean = knifeLean + (target - knifeLean) * (1 - exp(-elapsed / rate))

        let forkSettled = abs(angle) < 0.03 && abs(velocity) < 0.2
        if forkSettled { angle = 0; velocity = 0 }
        if !leaning && lean < 0.005 { lean = 0 }

        forkAngle = angle
        forkVelocity = velocity
        knifeLean = lean
        if forkSettled && lean == 0 {
            timer?.invalidate()
            timer = nil
        }
    }
}

private struct RestaurantSwitchEffect: ViewModifier {
    let offset: CGFloat
    let opacity: Double
    let scale: CGFloat

    func body(content: Content) -> some View {
        content
            .scaleEffect(scale)
            .offset(x: offset)
            .opacity(opacity)
    }
}

/// The opening hours in the header. When the status format stands in for
/// the published hours, clicking shows the hours for three seconds, and
/// clicking again hides them straight away.
private struct HoursPeekLabel: View {
    let text: Text
    let range: Text?
    let restaurantCode: String
    @State private var peeking = false
    @State private var revert: Task<Void, Never>?

    var body: some View {
        let label = (peeking ? range : nil) ?? text
        label
            .lineLimit(1)
            .fixedSize()
            .contentTransition(.opacity)
            .contentShape(Rectangle())
            .onTapGesture(perform: toggle)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(range.map { text + Text(", ") + $0 } ?? text)
            .onChange(of: restaurantCode) { _ in hide(animated: false) }
            .onDisappear { revert?.cancel() }
    }

    private func toggle() {
        guard range != nil else { return }
        if peeking {
            hide(animated: true)
            return
        }
        withAnimation(.easeInOut(duration: 0.2)) { peeking = true }
        revert = Task { @MainActor in
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            guard !Task.isCancelled else { return }
            withAnimation(.easeInOut(duration: 0.3)) { peeking = false }
        }
    }

    private func hide(animated: Bool) {
        revert?.cancel()
        revert = nil
        if animated {
            withAnimation(.easeInOut(duration: 0.2)) { peeking = false }
        } else {
            peeking = false
        }
    }
}
