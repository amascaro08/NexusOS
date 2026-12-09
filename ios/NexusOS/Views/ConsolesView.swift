// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

struct ConsolesView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                controllerBanner
                if !model.remotePlayAvailable {
                    message("Remote Play isn't available for this account.",
                            detail: "Turn on Remote features on your Xbox: Settings → Devices & connections → Remote features.")
                } else if model.consoles.isEmpty {
                    if model.loadingConsoles {
                        ProgressView("Looking for your consoles…")
                            .frame(maxWidth: .infinity, minHeight: 200)
                    } else {
                        message("No consoles found",
                                detail: "Make sure your Xbox is signed in to the same account and Remote features are on.")
                    }
                } else {
                    // One column on a phone, more on iPad and wide windows.
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 300), spacing: 16)], spacing: 16) {
                        ForEach(model.consoles) { ConsoleCard(console: $0) }
                    }
                }
                if let error = model.lastError {
                    Text(error).font(.footnote).foregroundStyle(.red)
                }
            }
            .padding()
        }
        .navigationTitle("My Xbox")
        .refreshable { model.refreshConsoles() }
        .toolbar {
            Button {
                model.refreshConsoles()
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .keyboardShortcut("r", modifiers: .command)
        }
        .onAppear {
            if model.consoles.isEmpty { model.refreshConsoles() }
        }
        .onChange(of: model.consoles) { model.getReady() }
    }

    @ViewBuilder private var controllerBanner: some View {
        HStack(spacing: 12) {
            Image(systemName: controllers.hasController ? "gamecontroller.fill" : "gamecontroller")
                .foregroundStyle(controllers.hasController ? Theme.accent : .secondary)
            Text(controllers.hasController
                 ? controllers.names.joined(separator: ", ")
                 : "Connect a controller (Xbox, DualSense, Backbone…) in Bluetooth settings to play.")
                .font(.subheadline)
                .foregroundStyle(controllers.hasController ? .primary : .secondary)
            Spacer()
        }
        .padding(14)
        .background(Theme.card, in: .rect(cornerRadius: 14))
    }

    private func message(_ title: String, detail: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.headline)
            Text(detail).font(.subheadline).foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(20)
        .background(Theme.card, in: .rect(cornerRadius: 16))
    }
}

struct ConsoleCard: View {
    @EnvironmentObject private var model: AppModel
    let console: Console

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top) {
                Image(systemName: "xbox.logo")
                    .font(.system(size: 30))
                    .foregroundStyle(Theme.accent)
                    .frame(width: 52, height: 52)
                    .background(Theme.accent.opacity(0.14), in: .rect(cornerRadius: 12))
                VStack(alignment: .leading, spacing: 4) {
                    Text(console.name).font(.title3.weight(.semibold)).lineLimit(1)
                    Text(console.typeLabel).font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer()
                Text(console.powerLabel)
                    .font(.caption.weight(.semibold))
                    .padding(.horizontal, 10).padding(.vertical, 4)
                    .background((console.isOn ? Theme.accent : Color.gray).opacity(0.22), in: .capsule)
            }
            if console.wirelessWarning {
                Label("This console is on Wi-Fi. A wired connection streams more smoothly.",
                      systemImage: "wifi.exclamationmark")
                    .font(.footnote).foregroundStyle(.orange)
            }
            Button {
                model.play(console)
            } label: {
                Label(console.canPlay ? "Play" : "Turn on your console to play",
                      systemImage: console.canPlay ? "play.fill" : "power")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            .disabled(!console.canPlay)
        }
        .padding(18)
        .background(Theme.card, in: .rect(cornerRadius: 18))
        .overlay(RoundedRectangle(cornerRadius: 18).stroke(Theme.cardBorder))
        .contentShape(.hoverEffect, .rect(cornerRadius: 18))
        .hoverEffect(.lift)
    }
}
