import HealthKit
import SwiftUI

struct Steps: View {
    private let store = HKHealthStore()
    private var status = State(initialValue: "Passi di oggi")
    private var loading = State(initialValue: false)

    var body: some View {
        VStack(spacing: 16) {
            Text(status.wrappedValue).font(.title2)
            Button("Leggi passi") {
                Task { await refresh() }
            }
            .disabled(loading.wrappedValue)
        }
        .padding()
    }

    @MainActor private func refresh() async {
        guard HKHealthStore.isHealthDataAvailable() else {
            status.wrappedValue = "Dati Salute non disponibili"
            return
        }
        loading.wrappedValue = true
        defer { loading.wrappedValue = false }
        let steps = HKQuantityType(.stepCount)
        do {
            try await store.requestAuthorization(toShare: [], read: [steps])
            let now = Date()
            let day = HKQuery.predicateForSamples(
                withStart: Calendar.current.startOfDay(for: now), end: now
            )
            let query = HKStatisticsQueryDescriptor(
                predicate: .quantitySample(type: steps, predicate: day),
                options: .cumulativeSum
            )
            let result = try await query.result(for: store)
            guard let count = result?.sumQuantity()?.doubleValue(for: .count()) else {
                status.wrappedValue = "Nessun dato leggibile oggi"
                return
            }
            status.wrappedValue = "\(Int(count)) passi oggi"
        } catch {
            status.wrappedValue = error.localizedDescription
        }
    }
}
