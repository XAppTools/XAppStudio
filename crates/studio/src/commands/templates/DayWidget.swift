import SwiftUI
import WidgetKit

struct Day: TimelineEntry {
    let date: Date
}

struct DayProvider: TimelineProvider {
    func placeholder(in context: Context) -> Day { Day(date: .now) }

    func getSnapshot(in context: Context, completion: @escaping (Day) -> Void) {
        completion(Day(date: .now))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Day>) -> Void) {
        let now = Date()
        let midnight = Calendar.current.dateInterval(of: .day, for: now)?.end
        completion(Timeline(entries: [Day(date: now)], policy: .after(midnight ?? now.addingTimeInterval(3600))))
    }
}

@main
struct DayWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "__NAME__.day", provider: DayProvider()) { entry in
            Text(entry.date, style: .date)
                .font(.headline)
                .containerBackground(.fill.tertiary, for: .widget)
        }
        .configurationDisplayName("__NAME__")
        .description("Mostra la data di oggi.")
        .supportedFamilies([.systemSmall, .systemMedium])
    }
}
