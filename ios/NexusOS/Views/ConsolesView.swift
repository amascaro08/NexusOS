// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

/// My Xbox: your consoles, with Remote Play, wake and turn off.
struct MyXboxView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @Binding var showSettings: Bool

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                controllerBanner
                if !model.remotePlayAvailable {
                    NoticeCard(systemImage: "antenna.radiowaves.left.and.right.slash",
                               title: "Remote Play is off",
                               message: "On your Xbox, open Settings → Devices & connections → Remote features and turn on Enable remote features.")
                } else if model.consoles.isEmpty {
                    if model.loadingConsoles {
                        ProgressView("Looking for your consoles…").frame(maxWidth: .infinity, minHeight: 200)
                    } else {
                        NoticeCard(systemImage: "xbox.logo",
                                   title: "No consoles found",
                                   message: "Sign in to your Xbox with the same account and turn on Remote features.",
                                   action: ("Look again", { model.refreshConsoles() }))
                    }
                } else {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 320), spacing: 16)], spacing: 16) {
                        ForEach(model.consoles) { ConsoleCard(console: $0) }
                    }
                    ForEach(model.consoles) { console in
                        if let games = model.installed[console.id], !games.isEmpty {
                            GameShelf(title: "Installed on \(console.name)",
                                      subtitle: "Pick one and it starts on the console.",
                                      games: games, width: 118)
                                .padding(.horizontal, -16)
                        }
                    }
                }
                tips
            }
            .padding()
        }
        .background(Theme.background)
        .navigationTitle("My Xbox")
        .refreshable { model.refreshConsoles() }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { model.refreshConsoles() } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                    .keyboardShortcut("r", modifiers: .command)
            }
            ToolbarItem(placement: .topBarTrailing) { AccountButton(showSettings: $showSettings) }
        }
        .onAppear { if model.consoles.isEmpty { model.refreshConsoles() } }
        .onChange(of: model.consoles) { model.getReady() }
    }

    private var controllerBanner: some View {
        HStack(spacing: 12) {
            Image(systemName: controllers.hasController ? "gamecontroller.fill" : "hand.tap.fill")
                .foregroundStyle(controllers.hasController ? Theme.accentBright : .secondary)
            Text(controllers.hasController
                 ? controllers.names.joined(separator: ", ")
                 : "No controller connected: you'll get on-screen controls. Pair an Xbox, DualSense or Backbone controller in Bluetooth settings for the best feel.")
                .font(.subheadline)
                .foregroundStyle(controllers.hasController ? .primary : .secondary)
            Spacer()
        }
        .padding(14)
        .background(Theme.card, in: .rect(cornerRadius: 8))
    }

    private var tips: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Tips").font(.headline)
            Text("• Set your Xbox to Sleep power mode so you can wake it from here.\n• A wired console and 5 GHz Wi-Fi on this device give the smoothest picture.\n• Away from home, Remote Play works over mobile data too; lower the bitrate in Settings if it stutters.")
                .font(.footnote).foregroundStyle(.secondary)
        }
        .padding(.top, 8)
    }
}

struct ConsoleCard: View {
    @EnvironmentObject private var model: AppModel
    let console: Console

    private var waking: Bool { model.waking.contains(console.id) }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .top) {
                Image(systemName: console.symbol)
                    .font(.system(size: 30))
                    .foregroundStyle(console.isOn ? Theme.accentBright : .secondary)
                    .frame(width: 56, height: 56)
                    .background(Theme.accent.opacity(console.isOn ? 0.22 : 0.08), in: .rect(cornerRadius: 8))
                VStack(alignment: .leading, spacing: 4) {
                    Text(console.name).font(.title3.weight(.semibold)).lineLimit(1)
                    Text(console.typeLabel).font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer()
                HStack(spacing: 6) {
                    if waking { ProgressView().controlSize(.mini) }
                    Text(waking ? "Waking" : console.powerLabel)
                }
                .font(.caption.weight(.semibold))
                .padding(.horizontal, 10).padding(.vertical, 5)
                .background((console.isOn ? Theme.accent : Color.gray).opacity(0.25), in: .rect(cornerRadius: 4))
            }
            if console.wirelessWarning {
                Label("This console is on Wi-Fi. A wired connection streams more smoothly.",
                      systemImage: "wifi.exclamationmark")
                    .font(.footnote).foregroundStyle(Theme.warn)
            }
            HStack(spacing: 10) {
                Button { model.play(console) } label: {
                    Label(console.canWake ? "Play" : "Remote Play", systemImage: "play.fill")
                }
                .buttonStyle(.nexus(.primary, fullWidth: true))
                .disabled(!console.canPlay)

                if console.canWake {
                    Button { model.wake(console) } label: {
                        Label("Turn on", systemImage: "power")
                    }
                    .buttonStyle(.nexus(.secondary, fullWidth: true))
                    .disabled(waking)
                }
                Menu {
                    Button { model.refreshConsoles() } label: { Label("Refresh status", systemImage: "arrow.clockwise") }
                    if console.isOn && console.remoteManagement {
                        Button(role: .destructive) { model.turnOff(console) } label: {
                            Label("Turn off console", systemImage: "power")
                        }
                    }
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.headline)
                        .frame(width: Metrics.buttonHeight, height: Metrics.buttonHeight)
                        .background(Theme.tileHigh, in: .rect(cornerRadius: Metrics.buttonRadius, style: .continuous))
                }
                .accessibilityLabel("More")
            }
            if !console.canPlay && !console.canWake {
                Text("Turn on your Xbox, or set it to Sleep power mode so NexusOS can wake it.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .padding(18)
        .background(Theme.card, in: .rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Theme.cardBorder))
        .hoverEffect(.lift)
    }
}
