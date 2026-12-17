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

/// NexusOS: a key for a cloud game with native mouse and keyboard (Windows key code
/// from nexus_key_vk). Ignored outside cloud streams.
void nexus_core_keyboard(NexusCore *core, uint8_t vkey, bool pressed);
/// NexusOS: mouse movement in pixels (y down), the wheel (120 per notch, up positive)
/// and held buttons (1 left, 2 right, 4 middle, 8 back, 16 forward) for a cloud game
/// with native mouse and keyboard. Ignored outside cloud streams.
void nexus_core_mouse(NexusCore *core, int32_t dx, int32_t dy, int32_t wheel, uint8_t buttons);

/// NexusOS: the keyboard and mouse as a controller (same keys as the Linux app).
typedef struct NexusMkb NexusMkb;
/// A sampled controller. Sticks use GameController semantics (up = +1).
typedef struct NexusPadState {
    uint16_t buttons;
    float left_x, left_y, right_x, right_y;
    float left_trigger, right_trigger;
} NexusPadState;
NexusMkb *nexus_mkb_new(void);
void nexus_mkb_free(NexusMkb *mkb);
/// {"sensitivity":1.0,"invertY":false,"keyMap":{"Space":"a"}}; missing fields stay.
void nexus_mkb_configure(NexusMkb *mkb, const char *config_json);
/// {"keyMap":{…},"isDefault":true,"actions":[{"id","label","keys":[…]}]};
/// free with nexus_string_free.
char *nexus_mkb_describe(const NexusMkb *mkb);
/// Binds a key name to an action; false when refused (F1, unknown action).
bool nexus_mkb_rebind(NexusMkb *mkb, const char *action, const char *key);
void nexus_mkb_reset_keys(NexusMkb *mkb);
/// A key or mouse button by name; returns whether the game uses it.
bool nexus_mkb_key(NexusMkb *mkb, const char *name, bool pressed);
void nexus_mkb_wheel(NexusMkb *mkb, float notches, double now);
/// Mouse movement, x right and y down.
void nexus_mkb_motion(NexusMkb *mkb, float dx, float dy);
void nexus_mkb_release_all(NexusMkb *mkb);
/// Samples the controller; false when at rest with nothing pending.
bool nexus_mkb_sample(NexusMkb *mkb, double now, NexusPadState *out);
/// Key-map name of a HID usage (GCKeyCode), static, or NULL.
const char *nexus_key_name_for_hid(uint16_t usage);
/// Windows key code for a key name, or 0.
uint8_t nexus_key_vk(const char *name);
/// A key name as people read it; free with nexus_string_free.
char *nexus_key_display_name(const char *name);
void nexus_string_free(char *ptr);

/// Stops any stream and frees the engine.
void nexus_core_free(NexusCore *core);

/// Engine version (static string).
const char *nexus_core_version(void);

#ifdef __cplusplus
}
#endif

#endif
