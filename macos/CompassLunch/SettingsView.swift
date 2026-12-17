import Combine
import SwiftUI

@MainActor
final class SettingsState: ObservableObject {
    private let appModel: AppModel
    private var appModelObservation: AnyCancellable?

    init(appModel: AppModel) {
        self.appModel = appModel
        appModelObservation = appModel.objectWillChange.sink { [weak self] _ in
            self?.objectWillChange.send()
        }
    }

    var language: AppLanguage { appModel.language }
    var launchAtLogin: Bool { appModel.launchAtLogin }
    var launchAtLoginRequiresApproval: Bool {
        appModel.launchAtLoginRequiresApproval
    }
    var showPrices: Bool { appModel.showPrices }
    var highlightedMeals: [String] { appModel.highlightedMeals }
    var highlightedIngredients: [String] { appModel.highlightedIngredients }
    var restaurantChoices: [RestaurantChoice] { appModel.restaurantChoices }

    func setRestaurant(_ id: String, shown: Bool) {
        objectWillChange.send()
        appModel.setRestaurant(id, shown: shown)
    }

    func moveRestaurant(_ id: String, by delta: Int) {
        objectWillChange.send()
        appModel.moveRestaurant(id, by: delta)
    }

    var canSortByDistance: Bool { appModel.canSortByDistance }
    var nearestRestaurant: String { appModel.nearestRestaurant }

    func markNearestRestaurant(_ id: String) {
        objectWillChange.send()
        appModel.markNearestRestaurant(id)
    }

    func refreshCatalogIfNeeded() async {
        await appModel.refreshCatalogIfNeeded()
    }

    func binding<Value>(
        _ keyPath: ReferenceWritableKeyPath<AppModel, Value>
    ) -> Binding<Value> {
        Binding(
            get: { [appModel] in appModel[keyPath: keyPath] },
            set: { [weak self] value in
                guard let self else { return }
                objectWillChange.send()
                appModel[keyPath: keyPath] = value
            }
        )
    }

    func setLaunchAtLogin(_ enabled: Bool) {
        objectWillChange.send()
        appModel.setLaunchAtLogin(enabled)
    }

    func openLoginItemsSettings() {
        appModel.openLoginItemsSettings()
    }

    func addMealHighlight(_ value: String) {
        objectWillChange.send()
        appModel.addMealHighlight(value)
    }

    func removeMealHighlight(_ value: String) {
        objectWillChange.send()
        appModel.removeMealHighlight(value)
    }

    func addIngredientHighlight(_ value: String) {
        objectWillChange.send()
        appModel.addIngredientHighlight(value)
    }

    func removeIngredientHighlight(_ value: String) {
        objectWillChange.send()
        appModel.removeIngredientHighlight(value)
    }

    func runSetupAgain() {
        objectWillChange.send()
        appModel.hasCompletedSetup = false
    }

    func refresh() {
        objectWillChange.send()
        appModel.refreshLaunchAtLoginStatus()
    }
}

struct EmbeddedSettingsView: View {
    @State private var isShowingRestaurants = false

    var body: some View {
        ZStack {
            if isShowingRestaurants {
                RestaurantSettingsPage { isShowingRestaurants = false }
                    .transition(.move(edge: .trailing).combined(with: .opacity))
            } else {
                SettingsForm { isShowingRestaurants = true }
                    .transition(.move(edge: .leading).combined(with: .opacity))
            }
        }
        .animation(.easeOut(duration: 0.2), value: isShowingRestaurants)
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The restaurant list, opened from the Restaurants row under Display.
private struct RestaurantSettingsPage: View {
    @EnvironmentObject private var settings: SettingsState
    let back: () -> Void

    var body: some View {
        Form {
            Section {
                RestaurantListEditor(
                    choices: settings.restaurantChoices,
                    language: .en,
                    setShown: settings.setRestaurant,
                    move: settings.moveRestaurant,
                    nearest: settings.nearestRestaurant,
                    markNearest: settings.canSortByDistance
                        ? { settings.markNearestRestaurant($0) }
                        : nil
                )
            } header: {
                Button(action: back) {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 11, weight: .semibold))
                        Text("Restaurants")
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Back to Settings")
            } footer: {
                VStack(alignment: .leading, spacing: 4) {
                    Text("The arrows and number keys go through the shown restaurants in this order.")
                    if settings.canSortByDistance {
                        Text("\(Image(systemName: "location")) Mark the restaurant closest to you to sort the others by walking distance from it.")
                        // Attribution the OpenStreetMap licence asks for.
                        Link(
                            "Walking distances © OpenStreetMap contributors",
                            destination: URL(string: "https://www.openstreetmap.org/copyright")!
                        )
                        .font(LunchTrayFont.detail)
                    }
                }
                .foregroundStyle(Color.secondaryText)
            }
        }
        .task { await settings.refreshCatalogIfNeeded() }
    }
}

private struct SettingsForm: View {
    @EnvironmentObject private var settings: SettingsState
    let showRestaurants: () -> Void

    var body: some View {
        Form {
            Section("General") {
                Picker(
                    "Language",
                    selection: settings.binding(\.language)
                ) {
                    ForEach(AppLanguage.allCases) { language in
                        Text(language.title).tag(language)
                    }
                }

                Toggle(
                    "Launch at login",
                    isOn: Binding(
                        get: { settings.launchAtLogin },
                        set: settings.setLaunchAtLogin
                    )
                )

                if settings.launchAtLoginRequiresApproval {
                    Button("Open Login Items Settings…") {
                        settings.openLoginItemsSettings()
                    }
                }

                Button("Run First-Time Setup Again") {
                    settings.runSetupAgain()
                }
            }

            Section("Display") {
                Button(action: showRestaurants) {
                    HStack {
                        Text("Restaurants")
                        Spacer()
                        Text("\(settings.restaurantChoices.filter(\.isShown).count) shown")
                            .foregroundStyle(Color.secondaryText)
                        Image(systemName: "chevron.right")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(Color.secondaryText)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                Toggle(
                    "Show lunch names",
                    isOn: settings.binding(\.showLunchNames)
                )

                Picker("Opening hours", selection: settings.binding(\.hoursFormat)) {
                    ForEach(HoursFormat.allCases) { format in
                        Text(format.title(.en)).tag(format)
                    }
                }
                .pickerStyle(.segmented)

                Picker("Accent", selection: settings.binding(\.accent)) {
                    ForEach(AppAccent.allCases) { accent in
                        Text(accent.title).tag(accent)
                    }
                }
                .pickerStyle(.segmented)

                Toggle(
                    "Show prices",
                    isOn: settings.binding(\.showPrices)
                )
                Toggle(
                    "Student prices",
                    isOn: settings.binding(\.showStudentPrice)
                )
                .disabled(!settings.showPrices)
                Toggle(
                    "Staff prices",
                    isOn: settings.binding(\.showStaffPrice)
                )
                .disabled(!settings.showPrices)
                Toggle(
                    "Guest prices",
                    isOn: settings.binding(\.showGuestPrice)
                )
                .disabled(!settings.showPrices)
                Toggle(
                    "Show allergens and diets",
                    isOn: settings.binding(\.showAllergens)
                )
                Toggle(
                    "Show CO₂ emissions",
                    isOn: settings.binding(\.showCarbonEmissions)
                )
            }

            Section {
                HighlightEditor(
                    title: "Meals",
                    placeholder: "Meal name or text",
                    values: settings.highlightedMeals,
                    add: settings.addMealHighlight,
                    remove: settings.removeMealHighlight
                )

                Divider()

                HighlightEditor(
                    title: "Ingredients",
                    placeholder: "Ingredient or text",
                    values: settings.highlightedIngredients,
                    add: settings.addIngredientHighlight,
                    remove: settings.removeIngredientHighlight
                )

                Picker("Ingredient colour", selection: settings.binding(\.highlightColor)) {
                    ForEach(HighlightColor.allCases) { color in
                        Label {
                            Text(color.title)
                        } icon: {
                            Image(systemName: "circle.fill")
                                .foregroundStyle(color.swatch)
                        }
                        .tag(color)
                    }
                }
            } header: {
                Text("Highlights")
            } footer: {
                Text("Highlighted meals get a star. Dishes whose name or ingredients mention a highlighted ingredient are tinted in the colour above. Ingredients are only known for dishes with ⓘ.")
                    .foregroundStyle(Color.secondaryText)
            }
        }
        .onAppear {
            settings.refresh()
        }
    }
}

private struct HighlightEditor: View {
    let title: String
    let placeholder: String
    let values: [String]
    let add: (String) -> Void
    let remove: (String) -> Void

    @State private var draft = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(.headline)

            HStack {
                TextField(placeholder, text: $draft)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit(addDraft)

                Button("Add") {
                    addDraft()
                }
                .disabled(draft.normalizedWhitespace.isEmpty)
            }

            ForEach(values, id: \.self) { value in
                HStack {
                    Text(value)
                        .lineLimit(1)
                        .help(value)

                    Spacer()

                    Button {
                        remove(value)
                    } label: {
                        Image(systemName: "minus.circle")
                    }
                    .buttonStyle(LunchTrayIconButtonStyle())
                    .help("Remove")
                }
            }
        }
        .padding(.vertical, 3)
    }

    private func addDraft() {
        let value = draft.normalizedWhitespace
        guard !value.isEmpty else { return }
        add(value)
        draft = ""
    }
}

/// The restaurants in the user's order, each with a checkbox for whether the
/// panel shows it and arrows to move it, as in the Windows app. Used in
/// Settings and in the first-time setup.
struct RestaurantListEditor: View {
    let choices: [RestaurantChoice]
    let language: AppLanguage
    let setShown: (String, Bool) -> Void
    let move: (String, Int) -> Void
    /// The restaurant marked as closest to the user.
    var nearest: String? = nil
    /// Offered only when the restaurants' locations are known.
    var markNearest: ((String) -> Void)? = nil

    private var shownCount: Int { choices.filter(\.isShown).count }

    var body: some View {
        VStack(spacing: 2) {
            ForEach(Array(choices.enumerated()), id: \.element.id) { index, choice in
                HStack(spacing: 6) {
                    Toggle(
                        choice.restaurant.name,
                        isOn: Binding(
                            get: { choice.isShown },
                            set: { setShown(choice.id, $0) }
                        )
                    )
                    .toggleStyle(.checkbox)
                    .labelsHidden()
                    // The last shown restaurant stays shown.
                    .disabled(choice.isShown && shownCount <= 1)

                    // The number key, for the first ten shown, as in Windows.
                    Text(numberKey(for: choice) ?? "")
                        .font(LunchTrayFont.small)
                        .monospacedDigit()
                        .foregroundStyle(Color.secondaryText)
                        .frame(width: 14)
                        .accessibilityHidden(true)

                    Text(choice.restaurant.name)
                        .foregroundStyle(choice.isShown ? Color.primary : Color.secondaryText)
                        .lineLimit(1)
                        .contentShape(Rectangle())
                        .onTapGesture {
                            guard !(choice.isShown && shownCount <= 1) else { return }
                            setShown(choice.id, !choice.isShown)
                        }

                    Spacer(minLength: 8)

                    if let markNearest, choice.restaurant.location != nil {
                        nearestButton(choice: choice, mark: markNearest)
                    }

                    moveButton("chevron.up", choice: choice, delta: -1)
                        .disabled(index == 0)
                    moveButton("chevron.down", choice: choice, delta: 1)
                        .disabled(index == choices.count - 1)
                }
                .frame(minHeight: 24)
            }
        }
        .animation(.easeOut(duration: 0.15), value: choices)
    }

    /// "Which restaurant is closest to you?" instead of asking for the
    /// computer's location. The marked one shows a filled pin; the others a
    /// faint outline. Like radio buttons, the mark moves but never clears:
    /// a list sorted from no restaurant would make no sense.
    private func nearestButton(
        choice: RestaurantChoice,
        mark: @escaping (String) -> Void
    ) -> some View {
        let isNearest = choice.id == nearest
        return Button {
            if !isNearest { mark(choice.id) }
        } label: {
            Image(systemName: isNearest ? "location.fill" : "location")
                .font(.system(size: 11, weight: .semibold))
                .frame(width: 22, height: 22)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(isNearest ? Color.accentColor : Color.secondaryText.opacity(0.45))
        .help(
            isNearest
                ? (language == .fi ? "Lähin sinua" : "Closest to you")
                : (language == .fi ? "Merkitse lähimmäksi ja järjestä muut kävelymatkan mukaan" : "Mark as closest to you and sort the others by walking distance")
        )
        .accessibilityLabel(
            language == .fi
                ? "Lähin ravintola: \(choice.restaurant.name)"
                : "Closest restaurant: \(choice.restaurant.name)"
        )
        .accessibilityAddTraits(isNearest ? .isSelected : [])
    }

    /// "1"–"9" and "0" for the first ten shown restaurants.
    private func numberKey(for choice: RestaurantChoice) -> String? {
        guard choice.isShown else { return nil }
        let shown = choices.filter(\.isShown)
        guard let index = shown.firstIndex(where: { $0.id == choice.id }), index < 10
        else { return nil }
        return String((index + 1) % 10)
    }

    private func moveButton(_ symbol: String, choice: RestaurantChoice, delta: Int) -> some View {
        Button {
            move(choice.id, delta)
        } label: {
            Image(systemName: symbol)
                .font(.system(size: 11, weight: .semibold))
                .frame(width: 22, height: 22)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(Color.secondaryText)
        .accessibilityLabel(
            delta < 0
                ? (language == .fi ? "Siirrä ylös: \(choice.restaurant.name)" : "Move up: \(choice.restaurant.name)")
                : (language == .fi ? "Siirrä alas: \(choice.restaurant.name)" : "Move down: \(choice.restaurant.name)")
        )
    }
}
