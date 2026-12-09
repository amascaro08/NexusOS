// NexusOS — NexusCore.h
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.
//
// C interface of the NexusOS Rust engine for the iPhone/iPad app.
// Commands go in as JSON; results come back as JSON events (see ios/README.md).
//
// Threading: every callback may be invoked on any thread. The host keeps `context`
// and the functions valid until nexus_core_free() returns; after that no callback runs.

#ifndef NEXUS_CORE_H
#define NEXUS_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NexusCore NexusCore;

typedef struct NexusCallbacks {
    void *context;
    /// A UTF-8 JSON event; the string is only valid during the call.
    void (*on_event)(void *context, const char *json);
    /// One complete Annex-B H.264 access unit; only valid during the call.
    void (*on_video)(void *context, const uint8_t *data, size_t length);
    /// Keychain read: return a malloc()ed UTF-8 string (the core frees it) or NULL.
    char *(*keychain_read)(void *context, const char *key);
    /// Keychain write; return false on failure.
    bool (*keychain_write)(void *context, const char *key, const char *value);
    /// Keychain delete; a missing item is success.
    bool (*keychain_remove)(void *context, const char *key);
} NexusCallbacks;

/// Gamepad button bits (xCloud input protocol layout).
enum {
    NEXUS_BUTTON_NEXUS = 1 << 1,
    NEXUS_BUTTON_MENU = 1 << 2,
    NEXUS_BUTTON_VIEW = 1 << 3,
    NEXUS_BUTTON_A = 1 << 4,
    NEXUS_BUTTON_B = 1 << 5,
    NEXUS_BUTTON_X = 1 << 6,
    NEXUS_BUTTON_Y = 1 << 7,
    NEXUS_BUTTON_DPAD_UP = 1 << 8,
    NEXUS_BUTTON_DPAD_DOWN = 1 << 9,
    NEXUS_BUTTON_DPAD_LEFT = 1 << 10,
    NEXUS_BUTTON_DPAD_RIGHT = 1 << 11,
    NEXUS_BUTTON_LEFT_SHOULDER = 1 << 12,
    NEXUS_BUTTON_RIGHT_SHOULDER = 1 << 13,
    NEXUS_BUTTON_LEFT_THUMB = 1 << 14,
    NEXUS_BUTTON_RIGHT_THUMB = 1 << 15,
};

/// Creates the engine. `config_json` may be NULL or e.g. {"locale":"en-GB"}.
/// Returns NULL on failure (an "error" event explains why).
NexusCore *nexus_core_new(const char *config_json, const NexusCallbacks *callbacks);

/// Runs one command, e.g. {"cmd":"signIn"}. Never blocks on the network.
void nexus_core_command(NexusCore *core, const char *command_json);

/// Controller state. Sticks use GameController semantics (up = +1); triggers 0…1.
void nexus_core_gamepad(NexusCore *core, uint8_t index, uint16_t buttons,
                        float left_x, float left_y, float right_x, float right_y,
                        float left_trigger, float right_trigger);

/// Stops any stream and frees the engine.
void nexus_core_free(NexusCore *core);

/// Engine version (static string).
const char *nexus_core_version(void);

#ifdef __cplusplus
}
#endif

#endif
