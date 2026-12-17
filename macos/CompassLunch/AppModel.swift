import AppKit
import Foundation
import ServiceManagement

protocol LoginItemService: AnyObject {
    var status: SMAppService.Status { get }
    func register() throws
    func unregister() throws
    func openSystemSettings()
}

final class SystemLoginItemService: LoginItemService {
    private let service = SMAppService.mainApp

    var status: SMAppService.Status {
        service.status
    }

    // Debug builds never touch the login item. They share the release
    // app's bundle ID, so registering one would point the login item at a
    // build folder that macOS empties on restart, and the app would then
    // not open at login.
    func register() throws {
        #if DEBUG
        NSLog("Debug build: not registering the login item")
        #else
        try service.register()
        #endif
    }

    func unregister() throws {
        #if DEBUG
        NSLog("Debug build: not unregistering the login item")
        #else
        try service.unregister()
        #endif
    }

    func openSystemSettings() {
        SMAppService.openSystemSettingsLoginItems()
    }
}

struct BackgroundPreloadAttempt: Codable, Equatable {
    var count: Int
    var lastAttempt: Date
}

enum MenuPreloadPolicy {
    static let maximumAttempts = 3
    static let retryInterval: TimeInterval = 60 * 60
    static let cutoffHour = 15

    static func permits(
        restaurantID: String,
        now: Date,
        calendar: Calendar = helsinkiCalendar
    ) -> Bool {
        // Mock menus exist for every day, including weekends.
        if MockMenus.isEnabled { return true }
        let components = calendar.dateComponents([.weekday, .hour], from: now)
        guard (components.hour ?? cutoffHour) < cutoffHour else { return false }
        switch components.weekday {
        case 1:
            return false
        case 7:
            return restaurantID == "snellmania"
        default:
            return true
        }
    }

    static func shouldAttempt(
        snapshot: MenuSnapshot?,
        attempt: BackgroundPreloadAttempt?,
        now: Date,
        calendar: Calendar = helsinkiCalendar
    ) -> Bool {
        if let snapshot,
           calendar.isDate(snapshot.fetchedAt, inSameDayAs: now),
           snapshot.isStale != true {
            switch snapshot.effectiveServiceStatus {
            case .serving, .closed:
                return false
            case .noMenu, .unknown:
                break
            }
        }
        guard (attempt?.count ?? 0) < maximumAttempts else { return false }
        let currentSnapshotDate = snapshot.flatMap {
            calendar.isDate($0.fetchedAt, inSameDayAs: now)
                ? $0.fetchedAt
                : nil
        }
        let mostRecent = [attempt?.lastAttempt, currentSnapshotDate]
            .compactMap { $0 }
            .max()
        return mostRecent.map { now.timeIntervalSince($0) >= retryInterval } ?? true
    }

    static var helsinkiCalendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "Europe/Helsinki")!
        return calendar
    }
}

enum ManualRefreshPolicy {
    static let cooldown: TimeInterval = 15 * 60

    static func permits(lastRefresh: Date?, now: Date) -> Bool {
        guard let lastRefresh else { return true }
        return now.timeIntervalSince(lastRefresh) >= cooldown
    }
}

@MainActor
final class AppModel: ObservableObject {
    static let shared = AppModel()

    @Published private(set) var snapshot: MenuSnapshot?
    @Published private(set) var isLoading = false
    @Published private(set) var errorMessage: String?

    @Published var selectedRestaurantCode: String {
        didSet {
            defaults.set(selectedRestaurantCode, forKey: Keys.restaurant)
            selectionDidChange()
        }
    }

    @Published var language: AppLanguage {
        didSet {
            defaults.set(language.rawValue, forKey: Keys.language)
            preloadGeneration &+= 1
            selectionDidChange()
            Task {
                await prepareMissingMenus()
                await prepareMenusInBackground()
            }
        }
    }

    @Published var showPrices: Bool {
        didSet {
            if showPrices && !hasSelectedPriceGroup {
                showStudentPrice = true
                showStaffPrice = true
                showGuestPrice = true
            }
            defaults.set(showPrices, forKey: Keys.showPrices)
        }
    }

    @Published var showStudentPrice: Bool {
        didSet {
            defaults.set(showStudentPrice, forKey: Keys.showStudentPrice)
            disablePricesIfNoGroupIsSelected()
        }
    }

    @Published var showStaffPrice: Bool {
        didSet {
            defaults.set(showStaffPrice, forKey: Keys.showStaffPrice)
            disablePricesIfNoGroupIsSelected()
        }
    }

    @Published var showGuestPrice: Bool {
        didSet {
            defaults.set(showGuestPrice, forKey: Keys.showGuestPrice)
            disablePricesIfNoGroupIsSelected()
        }
    }

    @Published var showAllergens: Bool {
        didSet { defaults.set(showAllergens, forKey: Keys.showAllergens) }
    }

    @Published var showCarbonEmissions: Bool {
        didSet {
            defaults.set(showCarbonEmissions, forKey: Keys.showCarbonEmissions)
        }
    }

    /// The lunch's name ("Lunch", "Vegetable lunch") after its price.
    @Published var showLunchNames: Bool {
        didSet { defaults.set(showLunchNames, forKey: Keys.showLunchNames) }
    }

    @Published var hoursFormat: HoursFormat {
        didSet { defaults.set(hoursFormat.rawValue, forKey: Keys.hoursFormat) }
    }

    @Published var accent: AppAccent {
        didSet { defaults.set(accent.rawValue, forKey: Keys.accent) }
    }

    @Published var highlightColor: HighlightColor {
        didSet { defaults.set(highlightColor.rawValue, forKey: Keys.highlightColor) }
    }

    // False until the first-launch setup in the panel is finished.
    @Published var hasCompletedSetup: Bool {
        didSet { defaults.set(hasCompletedSetup, forKey: Keys.hasCompletedSetup) }
    }

    @Published private(set) var launchAtLogin = false
    @Published private(set) var launchAtLoginRequiresApproval = false

    @Published private(set) var highlightedMeals: [String] {
        didSet { defaults.set(highlightedMeals, forKey: Keys.highlightedMeals) }
    }

    @Published private(set) var highlightedIngredients: [String] {
        didSet {
            defaults.set(highlightedIngredients, forKey: Keys.highlightedIngredients)
        }
    }

    /// Every restaurant the API offers, in the API's order.
    @Published private(set) var catalog: [Restaurant]

    /// The restaurant the user marked as closest to them. Always one:
    /// Snellmania, first in the default order, until the user picks another.
    @Published private(set) var nearestRestaurant: String {
        didSet { defaults.set(nearestRestaurant, forKey: Keys.nearestRestaurant) }
    }

    private var isRefreshingCatalog = false

    /// Every restaurant the user has seen, in their order. Restaurants the API
    /// drops stay listed, so one that returns keeps its place and visibility.
    @Published private(set) var restaurantOrder: [String] {
        didSet { defaults.set(restaurantOrder, forKey: Keys.restaurantOrder) }
    }

    /// Restaurants left out of the panel, by id.
    @Published private(set) var hiddenRestaurants: [String] {
        didSet { defaults.set(hiddenRestaurants, forKey: Keys.hiddenRestaurants) }
    }

    /// Every restaurant in the catalog in the user's order, with whether it
    /// is shown: the list in Settings and setup.
    var restaurantChoices: [RestaurantChoice] {
        var choices: [RestaurantChoice] = []
        for id in restaurantOrder {
            guard let restaurant = catalog.first(where: { $0.id == id }),
                  !choices.contains(where: { $0.id == id })
            else { continue }
            choices.append(RestaurantChoice(
                restaurant: restaurant,
                isShown: !hiddenRestaurants.contains(id)
            ))
        }
        // Not reconciled yet: the rest in the catalog's order.
        for restaurant in catalog where !choices.contains(where: { $0.id == restaurant.id }) {
            choices.append(RestaurantChoice(
                restaurant: restaurant,
                isShown: !hiddenRestaurants.contains(restaurant.id)
            ))
        }
        return choices
    }

    /// The shown restaurants in the user's order: the panel's pages, dots and
    /// number keys.
    var restaurants: [Restaurant] {
        let shown = restaurantChoices.filter(\.isShown).map(\.restaurant)
        return shown.isEmpty ? catalog : shown
    }

    private let defaults: UserDefaults
    private let cache: CacheStore
    private let service: MenuService
    private let loginItemService: LoginItemService
    private let nowProvider: () -> Date
    private var refreshTask: Task<Void, Never>?
    private var refreshGeneration = 0
    private var isPreloading = false
    private var isFetchingMissingMenus = false
    private var lastMissingMenusFetch: [AppLanguage: Date] = [:]
    private var preloadGeneration = 0
    private var preloadAttempts: [String: BackgroundPreloadAttempt] = [:]
    private var lastManualRefresh: Date?
    private var inFlightFetches: [String: InFlightFetch] = [:]
    @Published private var cooldownRevision = 0

    private struct InFlightFetch {
        let id: UUID
        let task: Task<MenuSnapshot, Error>
    }

    var selectedRestaurant: Restaurant {
        restaurants.first(where: { $0.id == selectedRestaurantCode })
            ?? restaurants[0]
    }

    var selectedRestaurantIndex: Int {
        restaurants.firstIndex(where: { $0.id == selectedRestaurantCode }) ?? 0
    }

    var activeClosure: SeasonalClosure? {
        snapshot?.closure
    }

    init(
        defaults: UserDefaults = .standard,
        cache: CacheStore = CacheStore(),
        service: MenuService = MenuService(),
        loginItemService: LoginItemService = SystemLoginItemService(),
        nowProvider: @escaping () -> Date = Date.init
    ) {
        self.defaults = defaults
        self.cache = cache
        self.service = service
        self.loginItemService = loginItemService
        self.nowProvider = nowProvider
        // The last catalog from the API, so its extras (locations) survive a
        // relaunch; the built-in list until the first fetch.
        catalog = defaults.data(forKey: Keys.restaurantCatalog)
            .flatMap { try? JSONDecoder().decode([Restaurant].self, from: $0) }
            .flatMap { $0.isEmpty ? nil : $0 }
            ?? Restaurant.fallbackRestaurants
        nearestRestaurant = defaults.string(forKey: Keys.nearestRestaurant)
            ?? "snellmania"
        restaurantOrder = defaults.stringArray(forKey: Keys.restaurantOrder) ?? []
        hiddenRestaurants = defaults.stringArray(forKey: Keys.hiddenRestaurants) ?? []

        let savedRestaurant = Restaurant.migratedID(
            defaults.string(forKey: Keys.restaurant) ?? "snellmania"
        )
        selectedRestaurantCode = Restaurant.fallbackRestaurants.contains(
            where: { $0.id == savedRestaurant }
        ) ? savedRestaurant : "snellmania"
        language = AppLanguage(rawValue: defaults.string(forKey: Keys.language) ?? "") ?? .fi
        showPrices = defaults.object(forKey: Keys.showPrices) as? Bool ?? true
        showStudentPrice = defaults.object(forKey: Keys.showStudentPrice) as? Bool ?? true
        showStaffPrice = defaults.object(forKey: Keys.showStaffPrice) as? Bool ?? true
        showGuestPrice = defaults.object(forKey: Keys.showGuestPrice) as? Bool ?? true
        showAllergens = defaults.object(forKey: Keys.showAllergens) as? Bool ?? true
        showCarbonEmissions =
            defaults.object(forKey: Keys.showCarbonEmissions) as? Bool ?? true
        // Replaces the old Classic/Standard/Compact layouts: only Compact
        // hid the names.
        showLunchNames = defaults.object(forKey: Keys.showLunchNames) as? Bool
            ?? (defaults.string(forKey: Keys.lunchLayout) != "compact")
        hoursFormat = HoursFormat(
            rawValue: defaults.string(forKey: Keys.hoursFormat) ?? ""
        ) ?? .range
        accent = AppAccent(
            rawValue: defaults.string(forKey: Keys.accent) ?? ""
        ) ?? .system
        highlightColor = HighlightColor(
            rawValue: defaults.string(forKey: Keys.highlightColor) ?? ""
        ) ?? .red
        highlightedMeals = defaults.stringArray(forKey: Keys.highlightedMeals) ?? []
        // Installs from before the setup existed have already chosen their
        // settings; the launch-at-login flag is set on every earlier launch.
        hasCompletedSetup = defaults.object(forKey: Keys.hasCompletedSetup) as? Bool
            ?? (defaults.object(forKey: Keys.launchAtLoginConfigured) != nil)
        highlightedIngredients =
            defaults.stringArray(forKey: Keys.highlightedIngredients) ?? []
        defaults.set(selectedRestaurantCode, forKey: Keys.restaurant)
        // Mock menus keep their fetch attempts in memory only, so a test run
        // neither skips fetching nor uses up the real app's attempts.
        preloadAttempts = MockMenus.isEnabled ? [:] : Self.decode(
            [String: BackgroundPreloadAttempt].self,
            from: defaults.data(forKey: Keys.preloadAttempts)
        ) ?? [:]
        lastManualRefresh = Self.decode(
            Date.self,
            from: defaults.data(forKey: Keys.lastManualRefresh)
        ) ?? Self.decode(
            [String: Date].self,
            from: defaults.data(forKey: Keys.legacyManualRefreshDates)
        )?.values.max()

        if showPrices && !hasSelectedPriceGroup {
            showPrices = false
            defaults.set(false, forKey: Keys.showPrices)
        }

        refreshLaunchAtLoginStatus()
        reconcileRestaurants()

        snapshot = cache.load(
            restaurantCode: selectedRestaurantCode,
            language: language
        )
        scheduleManualRefreshCooldownUpdateIfNeeded()
    }

    func refreshIfNeeded() async {
        await refreshIfNeeded(
            loadCachedSnapshot: true,
            allowUnpublishedRetry: true
        )
    }

    private func refreshIfNeeded(
        loadCachedSnapshot: Bool,
        allowUnpublishedRetry: Bool
    ) async {
        if let snapshot,
           snapshot.restaurantCode == selectedRestaurantCode,
           snapshot.language == language,
           Calendar.current.isDate(
               snapshot.fetchedAt,
               inSameDayAs: nowProvider()
           ) {
            if snapshot.isStale == true {
                if !allowUnpublishedRetry ||
                    nowProvider().timeIntervalSince(snapshot.fetchedAt) <
                    noMenuForegroundRetryInterval {
                    return
                }
            } else {
                switch snapshot.effectiveServiceStatus {
                case .serving, .closed:
                    return
                case .noMenu, .unknown:
                    if !allowUnpublishedRetry ||
                        nowProvider().timeIntervalSince(snapshot.fetchedAt) <
                        noMenuForegroundRetryInterval {
                        return
                    }
                }
            }
        }
        await performRefresh(
            loadCachedSnapshot: loadCachedSnapshot,
            cachePolicy: .useProtocolCachePolicy
        )
    }

    var canRefreshSelectedRestaurant: Bool {
        _ = cooldownRevision
        return ManualRefreshPolicy.permits(
            lastRefresh: lastManualRefresh,
            now: nowProvider()
        )
    }

    func refresh() async {
        guard canRefreshSelectedRestaurant else { return }
        beginManualRefreshCooldown()
        await performRefresh(
            loadCachedSnapshot: true,
            cachePolicy: .reloadRevalidatingCacheData
        )
    }

    private func performRefresh(
        loadCachedSnapshot: Bool,
        cachePolicy: URLRequest.CachePolicy
    ) async {
        refreshTask?.cancel()
        refreshGeneration &+= 1
        let generation = refreshGeneration
        let restaurant = selectedRestaurant
        let requestedLanguage = language

        isLoading = true
        errorMessage = nil
        if loadCachedSnapshot {
            snapshot = cache.load(
                restaurantCode: restaurant.id,
                language: requestedLanguage
            )
        } else if snapshot?.restaurantCode != restaurant.id
                    || snapshot?.language != requestedLanguage {
            snapshot = nil
        }

        let task = Task { [weak self] in
            guard let self else { return }
            defer {
                if generation == refreshGeneration {
                    isLoading = false
                }
            }

            do {
                let result = try await fetchSnapshot(
                    restaurant: restaurant,
                    language: requestedLanguage,
                    cachePolicy: cachePolicy
                )
                guard !Task.isCancelled else { return }
                guard restaurant.id == selectedRestaurantCode,
                      requestedLanguage == language
                else { return }
                snapshot = result
            } catch is CancellationError {
                return
            } catch {
                guard restaurant.id == selectedRestaurantCode,
                      requestedLanguage == language
                else { return }
                errorMessage = localizedFetchError(error)
            }
        }
        refreshTask = task
        await task.value
    }

    /// Fetches today's menus for every restaurant in one request when any of
    /// them isn't saved yet in the current language, at any hour. The
    /// background preload stops at 15:00, so without this, switching
    /// language in the evening left each restaurant to load on its own as
    /// it was swiped to.
    func prepareMissingMenus() async {
        let now = nowProvider()
        let requestedLanguage = language
        let isMissing = restaurants.contains { restaurant in
            guard let cached = cache.load(
                restaurantCode: restaurant.id,
                language: requestedLanguage
            ) else { return true }
            return !MenuPreloadPolicy.helsinkiCalendar.isDate(
                cached.fetchedAt,
                inSameDayAs: now
            )
        }
        guard isMissing, !isFetchingMissingMenus else { return }
        // A restaurant the API leaves out would otherwise trigger a fetch
        // on every panel open.
        if let last = lastMissingMenusFetch[requestedLanguage],
           now.timeIntervalSince(last) < 60 {
            return
        }
        lastMissingMenusFetch[requestedLanguage] = now
        isFetchingMissingMenus = true
        defer { isFetchingMissingMenus = false }

        guard let daily = try? await service.fetchDailySnapshot(
            language: requestedLanguage,
            now: now
        ), requestedLanguage == language
        else { return }

        updateCatalog(daily.restaurants)
        for menu in daily.menus {
            cache.save(menu)
        }
        if let selected = daily.menus.first(where: {
            $0.restaurantCode == selectedRestaurantCode
        }) {
            snapshot = selected
            errorMessage = nil
        }
    }

    func prepareMenusInBackground() async {
        guard !isPreloading else { return }
        isPreloading = true
        defer { isPreloading = false }

        let generation = preloadGeneration
        let requestedLanguage = language
        let now = nowProvider()
        prunePreloadAttempts(now: now)

        let candidates = restaurants.filter { restaurant in
            guard MenuPreloadPolicy.permits(
                restaurantID: restaurant.id,
                now: now
            ) else {
                return false
            }
            let cached = cache.load(
                restaurantCode: restaurant.id,
                language: requestedLanguage
            )
            let key = preloadKey(
                restaurantID: restaurant.id,
                language: requestedLanguage,
                now: now
            )
            if preloadAttempts[key] == nil,
               let cached,
               cached.effectiveServiceStatus == .noMenu,
               MenuPreloadPolicy.helsinkiCalendar.isDate(
                   cached.fetchedAt,
                   inSameDayAs: now
               ) {
                preloadAttempts[key] = BackgroundPreloadAttempt(
                    count: 1,
                    lastAttempt: cached.fetchedAt
                )
            }
            return MenuPreloadPolicy.shouldAttempt(
                snapshot: cached,
                attempt: preloadAttempts[key],
                now: now
            )
        }
        guard !candidates.isEmpty else { return }

        for restaurant in candidates {
            let key = preloadKey(
                restaurantID: restaurant.id,
                language: requestedLanguage,
                now: now
            )
            let previous = preloadAttempts[key]
            preloadAttempts[key] = BackgroundPreloadAttempt(
                count: (previous?.count ?? 0) + 1,
                lastAttempt: now
            )
        }
        persistPreloadAttempts()

        guard let daily = try? await service.fetchDailySnapshot(
            language: requestedLanguage,
            now: now
        ), generation == preloadGeneration,
           requestedLanguage == language
        else {
            return
        }

        updateCatalog(daily.restaurants)
        for menu in daily.menus {
            cache.save(menu)
        }
        if let selected = daily.menus.first(where: {
            $0.restaurantCode == selectedRestaurantCode
        }) {
            snapshot = selected
            errorMessage = nil
        }
    }

    private func fetchSnapshot(
        restaurant: Restaurant,
        language: AppLanguage,
        cachePolicy: URLRequest.CachePolicy
    ) async throws -> MenuSnapshot {
        let key = [
            restaurant.id,
            language.rawValue,
            localDateKey(nowProvider()),
            String(cachePolicy.rawValue)
        ].joined(separator: "|")
        if let inFlight = inFlightFetches[key] {
            let result = try await inFlight.task.value
            cache.save(result)
            return result
        }

        let id = UUID()
        let task = Task { [service] in
            try await service.fetch(
                restaurant: restaurant,
                language: language,
                now: nowProvider(),
                cachePolicy: cachePolicy
            )
        }
        inFlightFetches[key] = InFlightFetch(id: id, task: task)
        defer {
            if inFlightFetches[key]?.id == id {
                inFlightFetches.removeValue(forKey: key)
            }
        }
        let result = try await task.value
        cache.save(result)
        return result
    }

    func openRestaurantPage() {
        guard let url = snapshot?.restaurantURL ?? selectedRestaurant.pageURL else { return }
        NSWorkspace.shared.open(url)
    }

    func configureLaunchAtLoginIfNeeded() {
        guard !defaults.bool(forKey: Keys.launchAtLoginConfigured) else {
            refreshLaunchAtLoginStatus()
            return
        }

        do {
            switch loginItemService.status {
            case .enabled, .requiresApproval:
                break
            case .notRegistered, .notFound:
                try loginItemService.register()
            @unknown default:
                try loginItemService.register()
            }
            defaults.set(true, forKey: Keys.launchAtLoginConfigured)
        } catch {
            NSLog("Could not enable launch at login: %@", error.localizedDescription)
        }
        refreshLaunchAtLoginStatus()
    }

    func setLaunchAtLogin(_ enabled: Bool) {
        do {
            if enabled {
                switch loginItemService.status {
                case .enabled:
                    break
                case .requiresApproval:
                    loginItemService.openSystemSettings()
                case .notRegistered, .notFound:
                    try loginItemService.register()
                @unknown default:
                    try loginItemService.register()
                }
            } else if loginItemService.status != .notRegistered {
                try loginItemService.unregister()
            }
            defaults.set(true, forKey: Keys.launchAtLoginConfigured)
        } catch {
            NSLog("Could not update launch at login: %@", error.localizedDescription)
        }
        refreshLaunchAtLoginStatus()
    }

    func openLoginItemsSettings() {
        loginItemService.openSystemSettings()
    }

    func refreshLaunchAtLoginStatus() {
        switch loginItemService.status {
        case .enabled:
            launchAtLogin = true
            launchAtLoginRequiresApproval = false
        case .requiresApproval:
            launchAtLogin = true
            launchAtLoginRequiresApproval = true
        case .notRegistered, .notFound:
            launchAtLogin = false
            launchAtLoginRequiresApproval = false
        @unknown default:
            launchAtLogin = false
            launchAtLoginRequiresApproval = false
        }
    }

    func displayPrice(for group: LunchGroup) -> String {
        guard showPrices else { return "" }
        let selection = PriceSelection(
            student: showStudentPrice,
            staff: showStaffPrice,
            guest: showGuestPrice
        )
        if let prices = group.prices {
            var seen = Set<String>()
            return prices
                .filter { $0.isVisible(for: selection) }
                .map(\.displayText)
                .filter { seen.insert($0).inserted }
                .joined(separator: " / ")
        }
        return PriceFormatter.displayPrice(
            group.price,
            restaurantCode: selectedRestaurantCode,
            selection: selection
        )
    }

    func displayPrice(for offer: LunchOffer) -> String {
        showPrices ? offer.price.displayText : ""
    }

    func mealIsHighlighted(_ meal: String) -> Bool {
        TextHighlight.matches(meal, highlights: highlightedMeals)
    }

    /// A dish is tinted when a highlighted ingredient appears in its name
    /// or, for dishes with details, in its ingredient list.
    func ingredientsAreHighlighted(name: String, ingredients: String?) -> Bool {
        TextHighlight.matches(name, highlights: highlightedIngredients)
            || ingredients.map { TextHighlight.matches($0, highlights: highlightedIngredients) } == true
    }

    func hasExactMealHighlight(_ meal: String) -> Bool {
        TextHighlight.containsExact(meal, in: highlightedMeals)
    }

    func hasExactIngredientHighlight(_ ingredient: String) -> Bool {
        TextHighlight.containsExact(ingredient, in: highlightedIngredients)
    }

    func toggleMealHighlight(_ meal: String) {
        let value = meal.normalizedWhitespace
        guard !value.isEmpty else { return }
        if let index = highlightedMeals.firstIndex(
            where: {
                TextHighlight.normalized($0) == TextHighlight.normalized(value)
            }
        ) {
            highlightedMeals.remove(at: index)
        } else {
            highlightedMeals.append(value)
        }
    }

    func addMealHighlight(_ value: String) {
        highlightedMeals = addingHighlight(value, to: highlightedMeals)
    }

    func removeMealHighlight(_ value: String) {
        highlightedMeals = removingHighlight(value, from: highlightedMeals)
    }

    func addIngredientHighlight(_ value: String) {
        highlightedIngredients = addingHighlight(value, to: highlightedIngredients)
    }

    func toggleIngredientHighlight(_ value: String) {
        let normalizedValue = value.normalizedWhitespace
        guard !normalizedValue.isEmpty else { return }
        if hasExactIngredientHighlight(normalizedValue) {
            highlightedIngredients = removingHighlight(
                normalizedValue,
                from: highlightedIngredients
            )
        } else {
            highlightedIngredients = addingHighlight(
                normalizedValue,
                to: highlightedIngredients
            )
        }
    }

    func removeIngredientHighlight(_ value: String) {
        highlightedIngredients = removingHighlight(
            value,
            from: highlightedIngredients
        )
    }

    // MARK: - Restaurant list

    /// Shows or hides a restaurant. The last shown one stays shown.
    func setRestaurant(_ id: String, shown: Bool) {
        if shown {
            hiddenRestaurants.removeAll { $0 == id }
        } else {
            guard !hiddenRestaurants.contains(id),
                  restaurants.count > 1 || !restaurants.contains(where: { $0.id == id })
            else { return }
            hiddenRestaurants.append(id)
        }
        reconcileRestaurants()
    }

    /// Moves a restaurant one place up (-1) or down (+1) among those the API
    /// offers.
    func moveRestaurant(_ id: String, by delta: Int) {
        reconcileRestaurants()
        let listed = restaurantOrder.indices.filter { index in
            catalog.contains { $0.id == restaurantOrder[index] }
        }
        guard let position = listed.firstIndex(where: { restaurantOrder[$0] == id })
        else { return }
        let target = position + delta
        guard listed.indices.contains(target) else { return }
        restaurantOrder.swapAt(listed[position], listed[target])
    }

    /// Whether the catalog knows where the restaurants are.
    var canSortByDistance: Bool {
        catalog.filter { $0.location != nil }.count > 1
    }

    /// Marks `id` as closest to the user: puts it first and the rest by
    /// distance from it, and opens it. A one-time sort: the arrows can still
    /// adjust the order afterwards.
    func markNearestRestaurant(_ id: String) {
        nearestRestaurant = id
        sortRestaurantsByDistance(from: id)
    }

    /// Fetches the catalog when it has no locations or walking distances
    /// yet: the snapshot that carries it is otherwise only fetched when a
    /// menu is missing.
    func refreshCatalogIfNeeded() async {
        let isComplete = canSortByDistance
            && catalog.contains { $0.walkingMetres != nil }
        guard !isComplete, !isRefreshingCatalog else { return }
        isRefreshingCatalog = true
        defer { isRefreshingCatalog = false }
        let requestedLanguage = language
        guard let daily = try? await service.fetchDailySnapshot(
            language: requestedLanguage,
            now: nowProvider(),
            cachePolicy: .reloadRevalidatingCacheData
        ) else { return }
        updateCatalog(daily.restaurants)
        if requestedLanguage == language {
            for menu in daily.menus { cache.save(menu) }
        }
    }

    /// Restaurants without a location keep their places after the others.
    private func sortRestaurantsByDistance(from id: String) {
        reconcileRestaurants()
        let byID = Dictionary(
            catalog.map { ($0.id, $0) },
            uniquingKeysWith: { first, _ in first }
        )
        guard let origin = byID[id], origin.location != nil else { return }
        let distances = restaurantOrder.enumerated().compactMap { offset, other in
            byID[other].flatMap { origin.distance(to: $0) }.map { (offset, other, $0) }
        }
        let sorted = distances
            // The chosen one first even when another shares its building;
            // ties keep their current order.
            .sorted { left, right in
                (left.1 == id ? 0 : 1, left.2, left.0)
                    < (right.1 == id ? 0 : 1, right.2, right.0)
            }
            .map(\.1)
        restaurantOrder = sorted + restaurantOrder.filter { !sorted.contains($0) }
        hiddenRestaurants.removeAll { $0 == id }
        selectedRestaurantCode = id
    }

    private func updateCatalog(_ restaurants: [Restaurant]) {
        guard !restaurants.isEmpty, restaurants != catalog else { return }
        catalog = restaurants
        if let data = try? JSONEncoder().encode(restaurants) {
            defaults.set(data, forKey: Keys.restaurantCatalog)
        }
        reconcileRestaurants()
    }

    /// Brings the order and hidden list up to date with the catalog and keeps
    /// the selection on a shown restaurant, as the Windows app does. A first
    /// run shows the first ten, one per number key; later, a restaurant new to
    /// the catalog goes at the end, shown unless ten are already shown.
    private func reconcileRestaurants() {
        var order = restaurantOrder
        var hidden = hiddenRestaurants
        let offered = Set(catalog.map(\.id))
        for restaurant in catalog where !order.contains(restaurant.id) {
            let shownCount = order.filter {
                offered.contains($0) && !hidden.contains($0)
            }.count
            order.append(restaurant.id)
            if shownCount >= 10 && !hidden.contains(restaurant.id) {
                hidden.append(restaurant.id)
            }
        }
        // Never leave the panel empty.
        if !order.contains(where: { offered.contains($0) && !hidden.contains($0) }),
           let first = order.first(where: { offered.contains($0) }) {
            hidden.removeAll { $0 == first }
        }
        if order != restaurantOrder { restaurantOrder = order }
        if hidden != hiddenRestaurants { hiddenRestaurants = hidden }

        if !restaurants.contains(where: { $0.id == selectedRestaurantCode }),
           let first = restaurants.first {
            selectedRestaurantCode = first.id
        }
    }

    func selectPreviousRestaurant() {
        let previousIndex = (selectedRestaurantIndex - 1 + restaurants.count) % restaurants.count
        selectedRestaurantCode = restaurants[previousIndex].id
    }

    func selectNextRestaurant() {
        let nextIndex = (selectedRestaurantIndex + 1) % restaurants.count
        selectedRestaurantCode = restaurants[nextIndex].id
    }

    @discardableResult
    func selectRestaurant(shortcutNumber: Int) -> Bool {
        let index = shortcutNumber == 0 ? 9 : shortcutNumber - 1
        guard restaurants.indices.contains(index) else { return false }
        selectedRestaurantCode = restaurants[index].id
        return true
    }

    private func selectionDidChange() {
        refreshTask?.cancel()
        refreshGeneration &+= 1
        isLoading = false
        errorMessage = nil
        snapshot = cache.load(
            restaurantCode: selectedRestaurantCode,
            language: language
        )
        scheduleManualRefreshCooldownUpdateIfNeeded()
        Task {
            await refreshIfNeeded(
                loadCachedSnapshot: false,
                allowUnpublishedRetry: true
            )
        }
    }

    private func localizedFetchError(_ error: Error) -> String {
        if language == .fi {
            return snapshot == nil
                ? "Ruokalistan päivittäminen epäonnistui: \(error.localizedDescription)"
                : "Päivitys epäonnistui. Näytetään tallennettu ruokalista."
        }
        return snapshot == nil
            ? "Couldn’t update the menu: \(error.localizedDescription)"
            : "Update failed. Showing the cached menu."
    }

    private func addingHighlight(_ value: String, to highlights: [String]) -> [String] {
        let clean = value.normalizedWhitespace
        guard !clean.isEmpty,
              !highlights.contains(where: {
                  TextHighlight.normalized($0) == TextHighlight.normalized(clean)
              })
        else {
            return highlights
        }
        return highlights + [clean]
    }

    private func removingHighlight(_ value: String, from highlights: [String]) -> [String] {
        let key = TextHighlight.normalized(value)
        return highlights.filter { TextHighlight.normalized($0) != key }
    }

    private var hasSelectedPriceGroup: Bool {
        showStudentPrice || showStaffPrice || showGuestPrice
    }

    private func disablePricesIfNoGroupIsSelected() {
        if showPrices && !hasSelectedPriceGroup {
            showPrices = false
        }
    }

    private var noMenuForegroundRetryInterval: TimeInterval {
        30 * 60
    }

    private func beginManualRefreshCooldown() {
        let now = nowProvider()
        lastManualRefresh = now
        defaults.set(
            Self.encode(now),
            forKey: Keys.lastManualRefresh
        )
        defaults.removeObject(forKey: Keys.legacyManualRefreshDates)
        cooldownRevision &+= 1
        scheduleManualRefreshCooldownUpdateIfNeeded(now: now)
    }

    private func scheduleManualRefreshCooldownUpdateIfNeeded(
        now: Date? = nil
    ) {
        let now = now ?? nowProvider()
        guard let lastRefresh = lastManualRefresh else {
            return
        }
        let remaining = ManualRefreshPolicy.cooldown -
            now.timeIntervalSince(lastRefresh)
        guard remaining > 0 else { return }

        Task { [weak self] in
            try? await Task.sleep(
                nanoseconds: UInt64(remaining * 1_000_000_000)
            )
            guard !Task.isCancelled else { return }
            self?.cooldownRevision &+= 1
        }
    }

    private func preloadKey(
        restaurantID: String,
        language: AppLanguage,
        now: Date
    ) -> String {
        "\(localDateKey(now))|\(restaurantID)|\(language.rawValue)"
    }

    private func prunePreloadAttempts(now: Date) {
        let prefix = "\(localDateKey(now))|"
        let retained = preloadAttempts.filter { $0.key.hasPrefix(prefix) }
        guard retained != preloadAttempts else { return }
        preloadAttempts = retained
        persistPreloadAttempts()
    }

    private func persistPreloadAttempts() {
        guard !MockMenus.isEnabled else { return }
        defaults.set(
            Self.encode(preloadAttempts),
            forKey: Keys.preloadAttempts
        )
    }

    private func localDateKey(_ date: Date) -> String {
        let components = MenuPreloadPolicy.helsinkiCalendar.dateComponents(
            [.year, .month, .day],
            from: date
        )
        return String(
            format: "%04d-%02d-%02d",
            components.year ?? 0,
            components.month ?? 0,
            components.day ?? 0
        )
    }

    private static func encode<Value: Encodable>(_ value: Value) -> Data? {
        try? JSONEncoder().encode(value)
    }

    private static func decode<Value: Decodable>(
        _ type: Value.Type,
        from data: Data?
    ) -> Value? {
        guard let data else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }

    private enum Keys {
        static let restaurant = "restaurantCode"
        static let language = "language"
        static let showPrices = "showPrices"
        static let showStudentPrice = "showStudentPrice"
        static let showStaffPrice = "showStaffPrice"
        static let showGuestPrice = "showGuestPrice"
        static let showAllergens = "showAllergens"
        static let showCarbonEmissions = "showCarbonEmissions"
        static let lunchLayout = "lunchLayout"
        static let showLunchNames = "showLunchNames"
        static let restaurantCatalog = "restaurantCatalog"
        static let nearestRestaurant = "nearestRestaurant"
        static let accent = "accent"
        static let hoursFormat = "hoursFormat"
        static let highlightColor = "highlightColor"
        static let hasCompletedSetup = "hasCompletedSetup"
        static let launchAtLoginConfigured = "launchAtLoginConfigured"
        static let highlightedMeals = "highlightedMeals"
        static let highlightedIngredients = "highlightedIngredients"
        static let restaurantOrder = "restaurantOrder"
        static let hiddenRestaurants = "hiddenRestaurants"
        static let preloadAttempts = "backgroundPreloadAttempts"
        static let lastManualRefresh = "lastManualRefresh"
        static let legacyManualRefreshDates = "manualRefreshDates"
    }
}
