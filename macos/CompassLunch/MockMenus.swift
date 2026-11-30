import Foundation

// Test mode with made-up menus, for working on the UI on days without real
// ones (weekends, holidays). In a Debug build, turn it on with a marker file
// (the same idea as the Windows app's mock-cache-mode file) and relaunch:
//
//     touch ~/Library/Caches/CompassLunch/mock-menus     # on
//     rm ~/Library/Caches/CompassLunch/mock-menus        # off
//
// Any build also accepts the --mock-menus argument or LUNCHTRAY_MOCK_MENUS=1
// when the binary is started directly. The app then answers its own API
// requests with generated responses for the real restaurant list, so the
// normal parsing and rendering paths run. Nothing goes over the network, and
// the menus are cached in a separate folder so they never mix with real ones.
enum MockMenus {
    static let isEnabled: Bool = {
#if MOCK_MENUS && targetEnvironment(simulator)
        // The iOS project's Debug builds set MOCK_MENUS, so the simulator
        // (app and widget alike) always has menus to show. A real iPhone
        // gets real menus.
        return true
#endif
        let process = ProcessInfo.processInfo
        if process.arguments.contains("--mock-menus")
            || process.environment["LUNCHTRAY_MOCK_MENUS"] == "1" {
            return true
        }
#if DEBUG
        return FileManager.default.fileExists(atPath: markerURL.path)
#else
        return false
#endif
    }()

    static var markerURL: URL {
        let caches = FileManager.default
            .urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return caches.appendingPathComponent("CompassLunch/mock-menus")
    }

    /// A JSON body for an API request, or nil for paths the mock does not know.
    static func response(for url: URL) -> Data? {
        let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?
            .queryItems ?? []
        let language = query.first { $0.name == "language" }?.value ?? "fi"
        let date = query.first { $0.name == "date" }?.value ?? ""
        let fi = language == "fi"
        let path = url.pathComponents

        let body: [String: Any]
        if path.suffix(2) == ["v1", "snapshot"] {
            body = [
                "apiVersion": "v1",
                "schemaVersion": 1,
                "requestedLanguage": language,
                "date": date,
                "restaurants": restaurants.map { $0.json },
                "menus": restaurants.map { menu(for: $0, fi: fi, date: date) }
            ]
        } else if path.count >= 2, path[path.count - 1] == "menu",
                  let restaurant = restaurants.first(where: { $0.id == path[path.count - 2] }) {
            body = menu(for: restaurant, fi: fi, date: date)
        } else {
            return nil
        }
        return try? JSONSerialization.data(withJSONObject: body)
    }

    // MARK: - Restaurants

    private struct MockRestaurant {
        let id: String
        let order: Int
        let name: String

        var json: [String: Any] {
            [
                "id": id,
                "order": order,
                "name": ["fi": name, "en": name],
                "languages": ["fi", "en"]
            ]
        }
    }

    private static let restaurants: [MockRestaurant] = [
        "snellmania:Snellmania",
        "cafe-snellari:Cafe Snellari",
        "canthia:Canthia",
        "tietoteknia:Tietoteknia",
        "hyva-huomen-bioteknia:Hyvä Huomen Bioteknia",
        "antell-round:Antell Round",
        "antell-highway:Antell Highway",
        "mediteknia:Mediteknia",
        "pranzeria-sorrento:Pranzeria Sorrento",
        "caari:Caari"
    ].enumerated().map { index, entry in
        let parts = entry.split(separator: ":", maxSplits: 1).map(String.init)
        return MockRestaurant(id: parts[0], order: index + 1, name: parts[1])
    }

    // MARK: - Menus

    private static func menu(
        for restaurant: MockRestaurant,
        fi: Bool,
        date: String
    ) -> [String: Any] {
        var menu: [String: Any] = [
            "apiVersion": "v1",
            "schemaVersion": 1,
            "restaurant": restaurant.json,
            "requestedLanguage": fi ? "fi" : "en",
            "contentLanguage": fi ? "fi" : "en",
            "date": date,
            "offers": [] as [Any],
            "groups": [] as [Any],
            "freshness": ["isStale": false]
        ]

        func serving(_ hours: String, _ groups: [[String: Any]]) {
            menu["service"] = ["status": "serving", "hours": hours]
            menu["groups"] = groups
        }

        switch restaurant.id {
        case "snellmania":
            serving("10.30–14.00", [
                group("lunch", fi ? "Lounas" : "Lunch", studentStaffGuest("2.95", "7.10", "8.70"), [
                    item(
                        fi ? "Broileria kookos-currykastikkeessa" : "Chicken in coconut curry sauce",
                        tags: ["M", "G"],
                        ingredients: fi
                            ? "Broileri (40 %), kookosmaito, sipuli, paprika, curry, valkosipuli, inkivääri, suola."
                            : "Chicken (40 %), coconut milk, onion, bell pepper, curry, garlic, ginger, salt.",
                        co2: 0.31
                    ),
                    item(fi ? "Jasmiiniriisiä" : "Jasmine rice", tags: ["M", "G", "Veg"])
                ]),
                group("vegetarian", fi ? "Kasvislounas" : "Vegetarian lunch", studentStaffGuest("2.95", "7.10", "8.70"), [
                    item(
                        fi ? "Paahdettua kukkakaalia ja kikherne-tomaattipataa" : "Roasted cauliflower and chickpea tomato stew",
                        tags: ["Veg", "G"],
                        ingredients: fi
                            ? "Kukkakaali, kikherne, tomaattimurska, sipuli, oliiviöljy, kumina, korianteri, suola."
                            : "Cauliflower, chickpeas, crushed tomatoes, onion, olive oil, cumin, coriander, salt.",
                        co2: 0.09
                    ),
                    item(fi ? "Täysjyväbulguria" : "Wholegrain bulgur", tags: ["Veg"])
                ]),
                group("soup", fi ? "Keittolounas" : "Soup lunch", studentStaffGuest("2.70", "5.90", "7.20"), [
                    item(fi ? "Lohikeittoa" : "Salmon soup", tags: ["L", "G"])
                ]),
                group("dessert", fi ? "Jälkiruoka" : "Dessert", [price("1.80")], [
                    item(fi ? "Mustikkakiisseliä ja kermavaahtoa" : "Blueberry kissel with whipped cream", tags: ["L", "G"])
                ])
            ])
        case "cafe-snellari":
            serving("8.00–15.00", [
                group("salad", fi ? "Salaattibaari" : "Salad bar", studentStaffGuest("2.95", "6.40", "7.90"), [
                    item(
                        fi ? "Kvinoa-fetasalaattia, paahdettua kurpitsaa ja granaattiomenaa" : "Quinoa and feta salad with roasted pumpkin and pomegranate",
                        tags: ["L", "G"]
                    )
                ])
            ])
            menu["offers"] = [
                [
                    "id": "coffee",
                    "label": fi ? "Kahvi ja pulla" : "Coffee and a bun",
                    "price": ["amount": "3.20"],
                    "description": fi ? "Päivän leivonnainen vaihtuu." : "The pastry of the day changes daily."
                ]
            ]
        case "canthia":
            serving("10.30–13.30", [
                group("lunch", fi ? "Lounas" : "Lunch", studentStaffGuest("2.95", "7.10", "8.70"), [
                    item(
                        fi
                            ? "Uunissa haudutettua possunniskaa, omena-sinappikastiketta ja rosmariinilla maustettuja juureksia sekä puolukkaa"
                            : "Oven-braised pork neck with apple and mustard sauce, rosemary root vegetables and lingonberries",
                        tags: ["M", "G"]
                    )
                ]),
                group("vegetarian", fi ? "Kasvislounas" : "Vegetarian lunch", studentStaffGuest("2.95", "7.10", "8.70"), [
                    item(fi ? "Pinaattiohukaisia ja puolukkaa" : "Spinach pancakes with lingonberries", tags: ["L"])
                ])
            ])
        case "hyva-huomen-bioteknia":
            serving("7.30–14.00", [
                group("breakfast", fi ? "Aamupala" : "Breakfast", [price("4.50")], [
                    item(fi ? "Kaurapuuroa ja marjakeittoa" : "Oat porridge with berry soup", tags: ["M", "Veg"])
                ])
            ])
        case "antell-round":
            serving("10.45–13.30", [
                group("lunch", nil, studentStaffGuest("2.95", "6.90", "8.20"), [
                    item(fi ? "Jauhelihakastiketta" : "Minced meat sauce", tags: ["L", "G"]),
                    item(fi ? "Perunasosetta" : "Mashed potatoes", tags: ["L", "G"]),
                    item(fi ? "Kurkkusalaattia" : "Cucumber salad", tags: ["M", "G", "Veg"])
                ])
            ])
        case "pranzeria-sorrento":
            serving("11.00–14.00", [
                group("pizza", fi ? "Päivän pizza" : "Pizza of the day", [price("11.90")], [
                    item(fi ? "Pizza Diavola" : "Pizza Diavola", tags: ["L"])
                ]),
                group("pasta", fi ? "Päivän pasta" : "Pasta of the day", [price("12.90")], [
                    item(fi ? "Tagliatelle ai funghi" : "Tagliatelle ai funghi", tags: ["L", "Veg"])
                ])
            ])
        case "mediteknia":
            menu["service"] = ["status": "closed"]
            menu["closure"] = [
                "kind": "exceptional",
                "startsOn": date,
                "endsOn": shifted(date, days: 2),
                "reason": fi ? "Avoinna ma–to" : "Open Mon–Thu"
            ]
        case "caari":
            menu["service"] = ["status": "unknown"]
        default:
            // Tietoteknia and Antell Highway: no menu published.
            menu["service"] = ["status": "noMenu"]
        }
        return menu
    }

    // MARK: - Building blocks

    private static func group(
        _ id: String,
        _ title: String?,
        _ prices: [[String: Any]],
        _ items: [[String: Any]]
    ) -> [String: Any] {
        var group: [String: Any] = ["id": id, "prices": prices, "items": items]
        group["title"] = title
        return group
    }

    private static func item(
        _ name: String,
        tags: [String] = [],
        ingredients: String? = nil,
        co2: Double? = nil
    ) -> [String: Any] {
        var item: [String: Any] = ["name": name, "tags": tags]
        if ingredients != nil || co2 != nil {
            var recipe: [String: Any] = ["id": "mock-\(abs(name.hashValue))", "name": name]
            recipe["ingredients"] = ingredients
            recipe["co2eKilogramsPer100Grams"] = co2
            item["recipe"] = recipe
        }
        return item
    }

    private static func price(_ amount: String, _ audiences: [String]? = nil) -> [String: Any] {
        var price: [String: Any] = ["amount": amount, "currency": "EUR"]
        price["audiences"] = audiences
        return price
    }

    private static func studentStaffGuest(
        _ student: String,
        _ staff: String,
        _ guest: String
    ) -> [[String: Any]] {
        [price(student, ["student"]), price(staff, ["staff"]), price(guest, ["guest"])]
    }

    private static func shifted(_ date: String, days: Int) -> String {
        let formatter = DateFormatter()
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(identifier: "Europe/Helsinki")
        formatter.dateFormat = "yyyy-MM-dd"
        guard let parsed = formatter.date(from: date),
              let result = Calendar(identifier: .gregorian)
                .date(byAdding: .day, value: days, to: parsed)
        else { return date }
        return formatter.string(from: result)
    }
}
