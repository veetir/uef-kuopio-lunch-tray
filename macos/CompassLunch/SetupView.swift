import SwiftUI

// First-launch setup, shown in the menu bar panel (which opens by itself on
// the first launch): which restaurants to show and in what order, which prices to show, whether to show diet labels, how
// the menu looks, and which ingredients to highlight, the same steps as the
// iOS app's setup, then the keys for getting around the panel. Every step starts on the app's default, marked as such,
// so Continue always works, and everything can be changed later in Settings.
struct SetupView: View {
    @EnvironmentObject private var appModel: AppModel
    @EnvironmentObject private var panelState: PanelState
    @State private var step = 0
    @State private var newIngredient = ""

    private let stepCount = 6

    var body: some View {
        VStack(spacing: 0) {
            topBar
                .padding(.horizontal, 14)
                .padding(.vertical, 10)

            ScrollView {
                Group {
                    switch step {
                    case 0: pricesStep
                    case 1: dietLabelsStep
                    case 2: layoutStep
                    case 3: ingredientsStep
                    case 4: restaurantsStep
                    default: shortcutsStep
                    }
                }
                .id(step)
                .transition(.opacity)
                .padding(.horizontal, 20)
                .padding(.top, 8)
                .padding(.bottom, 16)
            }

            HStack {
                Spacer()
                Button {
                    if step == 3 { addTypedIngredient() }
                    if step == stepCount - 1 {
                        // Run again from Settings: land on the menu, not back in Settings.
                        panelState.isShowingSettings = false
                        appModel.hasCompletedSetup = true
                    } else {
                        withAnimation(.easeOut(duration: 0.15)) { step += 1 }
                    }
                } label: {
                    Text(step == stepCount - 1
                         ? localized("Done", "Valmis")
                         : localized("Continue", "Jatka"))
                        .frame(minWidth: 80)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut(.defaultAction)
            }
            .padding(.horizontal, 20)
            .padding(.bottom, 16)
        }
    }

    private func localized(_ english: String, _ finnish: String) -> String {
        appModel.language == .fi ? finnish : english
    }

    // MARK: - Chrome

    private var topBar: some View {
        HStack {
            Button {
                withAnimation(.easeOut(duration: 0.15)) { step -= 1 }
            } label: {
                Image(systemName: "chevron.left")
                    .font(.system(size: 13, weight: .semibold))
            }
            .buttonStyle(LunchTrayIconButtonStyle())
            .opacity(step > 0 ? 1 : 0)
            .disabled(step == 0)
            .help(localized("Back", "Takaisin"))

            Spacer()

            Picker("", selection: $appModel.language) {
                ForEach(AppLanguage.allCases) { language in
                    Text(language.rawValue.uppercased()).tag(language)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .frame(width: 84)
        }
        .overlay {
            PageDots(count: stepCount, index: step)
            .animation(.easeOut(duration: 0.15), value: step)
        }
    }

    private func heading(_ title: String, _ subtitle: String? = nil) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(.system(size: 20, weight: .bold))
            if let subtitle {
                Text(subtitle)
                    .font(LunchTrayFont.small)
                    .foregroundStyle(Color.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: - Step 1: prices

    private var pricesStep: some View {
        VStack(alignment: .leading, spacing: 16) {
            heading(localized("Customer group", "Asiakasryhmä"))
            VStack(spacing: 8) {
                ForEach(SetupPriceChoice.allCases) { choice in
                    OptionCard(
                        title: choice.title(appModel.language),
                        isSelected: priceChoice == choice,
                        isDefault: choice == .all,
                        language: appModel.language
                    ) {
                        priceChoice = choice
                    }
                }
            }
        }
    }

    /// The Mac app can show any mix of the three prices; setup offers all
    /// of them (the default), one of them, or none.
    private var priceChoice: SetupPriceChoice {
        get {
            guard appModel.showPrices else { return .none }
            switch (appModel.showStudentPrice, appModel.showStaffPrice, appModel.showGuestPrice) {
            case (true, false, false): return .student
            case (false, true, false): return .staff
            case (false, false, true): return .guest
            case (false, false, false): return .none
            default: return .all
            }
        }
        nonmutating set {
            guard newValue != .none else {
                appModel.showPrices = false
                return
            }
            // The model turns prices off whenever no group is selected, so
            // switch the new groups on before switching the others off;
            // otherwise Student -> Staff passes through "no group" and lands
            // on No prices.
            let groups: [(ReferenceWritableKeyPath<AppModel, Bool>, Bool)] = [
                (\.showStudentPrice, newValue == .all || newValue == .student),
                (\.showStaffPrice, newValue == .all || newValue == .staff),
                (\.showGuestPrice, newValue == .all || newValue == .guest)
            ]
            for (keyPath, on) in groups where on { appModel[keyPath: keyPath] = true }
            for (keyPath, on) in groups where !on { appModel[keyPath: keyPath] = false }
            appModel.showPrices = true
        }
    }

    // MARK: - Step 2: diet labels

    private var dietLabelsStep: some View {
        VStack(alignment: .leading, spacing: 16) {
            heading(localized("Show diet labels?", "Näytetäänkö ruokavaliomerkinnät?"))
            HStack(alignment: .top, spacing: 8) {
                OptionCard(
                    title: localized("Show", "Näytä"),
                    isSelected: appModel.showAllergens,
                    isDefault: true,
                    language: appModel.language,
                    example: AnyView(exampleDish(showLabels: true))
                ) {
                    appModel.showAllergens = true
                }
                OptionCard(
                    title: localized("Hide", "Piilota"),
                    isSelected: !appModel.showAllergens,
                    language: appModel.language,
                    example: AnyView(exampleDish(showLabels: false))
                ) {
                    appModel.showAllergens = false
                }
            }
        }
    }

    private func exampleDish(showLabels: Bool) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(localized("Chicken curry", "Broilericurrya"))
                .font(LunchTrayFont.small)
            Text("L, G, M")
                .font(LunchTrayFont.detail)
                .foregroundStyle(Color.secondaryText)
                .opacity(showLabels ? 1 : 0)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: - Step 3: menu layout

    private var layoutStep: some View {
        VStack(alignment: .leading, spacing: 16) {
            heading(localized("Menu", "Ruokalista"))
            HStack(alignment: .top, spacing: 8) {
                OptionCard(
                    title: localized("With lunch names", "Lounaiden nimet"),
                    isSelected: appModel.showLunchNames,
                    isDefault: true,
                    language: appModel.language,
                    example: AnyView(menuExample(showName: true))
                ) {
                    appModel.showLunchNames = true
                }
                OptionCard(
                    title: localized("Prices only", "Vain hinnat"),
                    isSelected: !appModel.showLunchNames,
                    language: appModel.language,
                    example: AnyView(menuExample(showName: false))
                ) {
                    appModel.showLunchNames = false
                }
            }

            heading(localized("Opening hours", "Aukioloajat"))
                .padding(.top, 4)
            HStack(alignment: .top, spacing: 8) {
                OptionCard(
                    title: HoursFormat.range.title(appModel.language),
                    isSelected: appModel.hoursFormat == .range,
                    isDefault: true,
                    language: appModel.language,
                    example: AnyView(hoursExample("10:30–14:00"))
                ) {
                    appModel.hoursFormat = .range
                }
                OptionCard(
                    title: HoursFormat.status.title(appModel.language),
                    isSelected: appModel.hoursFormat == .status,
                    language: appModel.language,
                    example: AnyView(statusExamples)
                ) {
                    appModel.hoursFormat = .status
                }
            }
        }
    }

    private func hoursExample(_ text: String) -> some View {
        Text(text)
            .font(LunchTrayFont.smallStrong)
            .monospacedDigit()
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Every state the status format goes through in a day, styled as in
    /// the panel, so it's clear the text changes with the time.
    private var statusExamples: some View {
        VStack(alignment: .leading, spacing: 4) {
            hoursExample(localized("Opens 10:30", "Avautuu 10:30"))
            hoursExample(localized("Open until 14:00", "Auki 14:00 asti"))
            hoursExample(localized("Closes in 12 min", "Sulkeutuu 12 min"))
                .italic()
            hoursExample(localized("Closed", "Suljettu"))
                .foregroundStyle(Color.secondaryText)
        }
    }

    /// A meal group as the panel draws it: the price on top, then the dish;
    /// the standard layout also names the group and gives it more room.
    private func menuExample(showName: Bool) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text("2,95 €")
                    .font(LunchTrayFont.bodyStrong)
                if showName {
                    Text(localized("Vegetarian", "Kasvis"))
                        .font(LunchTrayFont.detail)
                        .foregroundStyle(Color.secondaryText)
                }
            }
            Text(localized("Chickpea stew", "Kikhernepataa"))
                .font(LunchTrayFont.body)
                .padding(.leading, 8)
        }
        .lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: - Step 4: ingredients

    private var ingredientsStep: some View {
        VStack(alignment: .leading, spacing: 14) {
            heading(
                localized("Ingredients to watch for", "Korostettavat ainesosat"),
                localized(
                    "Dishes whose name or ingredients mention one of these are tinted. Ingredients are only known for dishes with ⓘ next to them.",
                    "Ruoat, joiden nimessä tai ainesosissa jokin näistä mainitaan, näkyvät korostettuina. Ainesosat tiedetään vain ruoista, joissa on ⓘ-merkki."
                )
            )

            HStack(spacing: 6) {
                TextField(localized("Ingredient", "Ainesosa"), text: $newIngredient)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit(addTypedIngredient)
                if !newIngredient.normalizedWhitespace.isEmpty {
                    Button(action: addTypedIngredient) {
                        Image(systemName: "plus.circle.fill")
                            .font(.system(size: 16))
                    }
                    .buttonStyle(.borderless)
                    .help(localized("Add", "Lisää"))
                }
            }

            if !appModel.highlightedIngredients.isEmpty {
                SetupFlowLayout(spacing: 6) {
                    ForEach(appModel.highlightedIngredients, id: \.self) { ingredient in
                        Chip(text: ingredient, systemImage: "xmark", isSelected: true) {
                            appModel.removeIngredientHighlight(ingredient)
                        }
                    }
                }
            }

            let suggestions = suggestedIngredients.filter {
                !TextHighlight.containsExact($0, in: appModel.highlightedIngredients)
            }
            if !suggestions.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    Text(localized("Suggestions", "Ehdotuksia"))
                        .font(LunchTrayFont.label)
                        .foregroundStyle(Color.secondaryText)
                    SetupFlowLayout(spacing: 6) {
                        ForEach(suggestions, id: \.self) { ingredient in
                            Chip(text: ingredient, systemImage: "plus", isSelected: false) {
                                appModel.addIngredientHighlight(ingredient)
                            }
                        }
                    }
                }
            }

            ingredientExample
        }
    }

    /// A sample dish that tints as soon as a chosen ingredient appears in
    /// its ingredients, with the matching words underlined as in the panel.
    private var ingredientExample: some View {
        let ingredients = localized(
            "chicken, cream, tomato, onion, wheat flour, milk, garlic, chili",
            "broileri, kerma, tomaatti, sipuli, vehnäjauho, maito, valkosipuli, chili"
        )
        let ranges = TextHighlight.matchingRanges(in: ingredients, highlights: appModel.highlightedIngredients)
        let name = localized("Chicken in tomato cream sauce", "Broileria tomaattikermakastikkeessa")
        let tinted = appModel.ingredientsAreHighlighted(name: name, ingredients: ingredients)
        var marked = Text("")
        var cursor = ingredients.startIndex
        for range in ranges {
            marked = marked + Text(String(ingredients[cursor..<range.lowerBound]))
            marked = marked + Text(String(ingredients[range])).underline()
            cursor = range.upperBound
        }
        marked = marked + Text(String(ingredients[cursor...]))

        return VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text(name)
                    .font(LunchTrayFont.body)
                Spacer(minLength: 8)
                Image(systemName: "info.circle.fill")
                    .foregroundStyle(Color.secondaryText)
            }
            marked
                .font(LunchTrayFont.detail)
                .foregroundStyle(Color.secondaryText)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            tinted ? appModel.highlightColor.fill : Color.primary.opacity(0.05),
            in: RoundedRectangle(cornerRadius: 8, style: .continuous)
        )
        .animation(.easeOut(duration: 0.2), value: tinted)
        .padding(.top, 4)
    }

    // MARK: - Step 5: restaurants

    private var restaurantsStep: some View {
        VStack(alignment: .leading, spacing: 16) {
            heading(
                localized("Restaurants", "Ravintolat"),
                localized(
                    "Choose the restaurants to show and their order. Mark the one closest to you with the pin to sort the others by walking distance (OpenStreetMap).",
                    "Valitse näytettävät ravintolat ja niiden järjestys. Merkitse lähin nastalla, niin muut järjestetään kävelymatkan mukaan (OpenStreetMap)."
                )
            )
            RestaurantListEditor(
                choices: appModel.restaurantChoices,
                language: appModel.language,
                setShown: { appModel.setRestaurant($0, shown: $1) },
                move: { appModel.moveRestaurant($0, by: $1) },
                nearest: appModel.nearestRestaurant,
                markNearest: appModel.canSortByDistance
                    ? { appModel.markNearestRestaurant($0) }
                    : nil
            )
            .task { await appModel.refreshCatalogIfNeeded() }
        }
    }

    // MARK: - Step 6: keyboard shortcuts

    private var shortcutsStep: some View {
        VStack(alignment: .leading, spacing: 16) {
            heading(localized("Keyboard shortcuts", "Pikanäppäimet"))
            VStack(alignment: .leading, spacing: 12) {
                shortcutRow(keys: ["←", "→"], localized("Switch restaurant", "Vaihda ravintolaa"))
                // The keys as they sit on the number row: 0 is the tenth
                // restaurant, so with ten or more the range ends at 0.
                shortcutRow(keys: ["1", "–", lastNumberKey], localized("Jump to a restaurant", "Siirry ravintolaan"))
                shortcutRow(keys: ["↑", "↓"], localized("Scroll the menu", "Selaa ruokalistaa"))
            }
        }
    }

    private var lastNumberKey: String {
        let count = appModel.restaurants.count
        return count >= 10 ? "0" : String(max(count, 1))
    }

    private func shortcutRow(keys: [String], _ action: String) -> some View {
        HStack(spacing: 14) {
            HStack(spacing: 4) {
                ForEach(Array(keys.enumerated()), id: \.offset) { _, key in
                    if key == "–" {
                        Text(key)
                            .font(LunchTrayFont.small)
                            .foregroundStyle(Color.secondaryText)
                    } else {
                        KeyCap(key)
                    }
                }
            }
            .frame(width: 92, alignment: .leading)
            Text(action)
                .font(LunchTrayFont.body)
        }
        .accessibilityElement(children: .combine)
    }

    private var suggestedIngredients: [String] {
        appModel.language == .fi
            ? ["tomaatti", "maito", "kananmuna", "vehnä", "soija", "seesami", "selleri",
               "sinappi", "pähkin", "kala", "katkarapu", "lupiini", "kerma", "juusto",
               "sieni", "sipuli", "chili", "kookos", "sianliha", "naudanliha"]
            : ["tomato", "milk", "egg", "wheat", "soy", "sesame", "celery",
               "mustard", "nut", "fish", "shrimp", "lupin", "cream", "cheese",
               "mushroom", "onion", "chili", "coconut", "pork", "beef"]
    }

    private func addTypedIngredient() {
        appModel.addIngredientHighlight(newIngredient)
        newIngredient = ""
    }
}

private enum SetupPriceChoice: String, CaseIterable, Identifiable {
    case all, student, staff, guest, none

    var id: String { rawValue }

    func title(_ language: AppLanguage) -> String {
        let fi = language == .fi
        switch self {
        case .all: return fi ? "Kaikki hinnat" : "All prices"
        case .student: return fi ? "Opiskelija" : "Student"
        case .staff: return fi ? "Henkilökunta" : "Staff"
        case .guest: return fi ? "Vierailija" : "Guest"
        case .none: return fi ? "Ei hintoja" : "No prices"
        }
    }
}

// MARK: - Pieces

private struct OptionCard: View {
    let title: String
    let isSelected: Bool
    /// Marks the choice the app starts with, under its title.
    var isDefault = false
    /// A line under the title saying what the option does, in place of
    /// "Default".
    var note: String?
    var language: AppLanguage = .fi
    var example: AnyView?
    let action: () -> Void

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        Button(action: action) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(title)
                            .font(LunchTrayFont.bodyStrong)
                        if let caption = note ?? (isDefault ? (language == .fi ? "Oletus" : "Default") : nil) {
                            Text(caption)
                                .font(LunchTrayFont.caption)
                                .foregroundStyle(Color.secondaryText)
                        }
                    }
                    Spacer(minLength: 4)
                    Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
                        .font(.system(size: 15))
                        .foregroundStyle(isSelected ? Color.accentColor : Color.secondaryText)
                }
                if let example {
                    example
                        .padding(10)
                        .background(.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                isSelected ? Color.accentColor.opacity(0.12) : Color.primary.opacity(0.05),
                in: shape
            )
            .overlay {
                shape.strokeBorder(
                    isSelected ? Color.accentColor.opacity(0.6) : Color.primary.opacity(0.08),
                    lineWidth: 1
                )
            }
            .contentShape(shape)
        }
        .buttonStyle(.plain)
    }
}

private struct KeyCap: View {
    let key: String

    init(_ key: String) { self.key = key }

    var body: some View {
        Text(key)
            .font(.system(size: 13, weight: .medium))
            .frame(minWidth: 26, minHeight: 24)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(Color.primary.opacity(0.18), lineWidth: 1)
            }
    }
}

private struct Chip: View {
    let text: String
    let systemImage: String
    let isSelected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Text(text)
                Image(systemName: systemImage)
                    .font(.system(size: 9, weight: .bold))
            }
            .font(LunchTrayFont.small)
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .foregroundStyle(isSelected ? Color.white : Color.primary)
            .background(
                isSelected ? Color.accentColor : Color.primary.opacity(0.08),
                in: Capsule()
            )
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
    }
}

/// Lays children out in rows, wrapping to the next row when one is full.
private struct SetupFlowLayout: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(subviews, width: proposal.width ?? .infinity)
        let height = rows.last.map { $0.y + $0.height } ?? 0
        let width = rows.map(\.width).max() ?? 0
        return CGSize(width: proposal.width ?? width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for row in arrange(subviews, width: bounds.width) {
            var x = bounds.minX
            for index in row.items {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(
                    at: CGPoint(x: x, y: bounds.minY + row.y),
                    proposal: ProposedViewSize(size)
                )
                x += size.width + spacing
            }
        }
    }

    private struct Row {
        var items: [Int] = []
        var y: CGFloat = 0
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> [Row] {
        var rows: [Row] = []
        var row = Row()
        for index in subviews.indices {
            let size = subviews[index].sizeThatFits(.unspecified)
            let needed = row.items.isEmpty ? size.width : row.width + spacing + size.width
            if !row.items.isEmpty && needed > width {
                rows.append(row)
                row = Row(y: row.y + row.height + spacing)
            }
            row.width = row.items.isEmpty ? size.width : row.width + spacing + size.width
            row.height = max(row.height, size.height)
            row.items.append(index)
        }
        if !row.items.isEmpty { rows.append(row) }
        return rows
    }
}
