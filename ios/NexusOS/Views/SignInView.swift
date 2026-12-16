// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

/// Microsoft device-code sign-in: the password is only ever typed on Microsoft's site.
struct SignInView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.openURL) private var openURL
    @State private var copied = false

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 48) { brand; panel.frame(maxWidth: 440) }
                .padding(48)
                .frame(minWidth: 820)
            VStack(spacing: 32) { brand; panel }
                .padding(24)
        }
    }

    private var brand: some View {
        VStack(alignment: .leading, spacing: 12) {
            NexusLogo(size: 64)
                .padding(.bottom, 4)
            Text("NexusOS").font(.largeTitle.bold())
            Text("Play your Xbox on this device with Remote Play.")
                .font(.title3)
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: 440, alignment: .leading)
    }

    @ViewBuilder private var panel: some View {
        VStack(alignment: .leading, spacing: 18) {
            switch model.auth {
            case let .code(code, url):
                Text("Enter this code on Microsoft's sign-in page").font(.headline)
                Text(code)
                    .font(.system(size: 40, weight: .bold, design: .monospaced))
                    .kerning(4)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(Theme.card, in: .rect(cornerRadius: 8))
                Button {
                    UIPasteboard.general.string = code
                    copied = true
                    if let url { openURL(url) }
                } label: {
                    Label("Copy code and open microsoft.com/link", systemImage: "safari")
                        .frame(maxWidth: .infinity)
                }
                .padButtonStyle(.borderedProminent, radius: Metrics.buttonRadius)
                .tint(Theme.accent)
                .controlSize(.large)
                if copied {
                    Text("Code copied. Come back here after signing in; NexusOS continues on its own.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                Button("Cancel", role: .cancel) { model.cancelSignIn() }
                    .padButtonStyle(.automatic, radius: 8)
            case .working:
                HStack(spacing: 12) {
                    ProgressView()
                    Text("Signing in…").foregroundStyle(.secondary)
                }
            default:
                Button {
                    model.signIn()
                } label: {
                    Label("Sign in with Microsoft", systemImage: "person.crop.circle.badge.checkmark")
                        .frame(maxWidth: .infinity)
                }
                .padButtonStyle(.borderedProminent, radius: Metrics.buttonRadius)
                .tint(Theme.accent)
                .controlSize(.large)
                .keyboardShortcut(.defaultAction)
                Text("You sign in on Microsoft's own page. NexusOS never sees your password; your sign-in stays in this device's Keychain.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
            if let error = model.lastError {
                Text(error).font(.footnote).foregroundStyle(.red)
            }
        }
        .padding(24)
        .background(Theme.card, in: .rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Theme.cardBorder))
    }
}
