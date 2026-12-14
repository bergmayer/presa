#ifndef PRESA_CORE_H
#define PRESA_CORE_H
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
typedef struct PresaClient PresaClient;
typedef struct { uint8_t *data; size_t length; } PresaBytes;
PresaClient *presa_start(const char *options, char **error, bool (*output_session)(bool active),
                             void *context, void (*updates_available)(void *context));
char *presa_send(const PresaClient *client, const char *command);
void presa_resync(const PresaClient *client);
PresaBytes presa_drain(const PresaClient *client);
PresaBytes presa_asset(const PresaClient *client, const char *id);
PresaBytes presa_character_art(const uint8_t *data, size_t length, const char *mode);
PresaBytes presa_activity_history(void);
void presa_record_error(const char *message);
void presa_stop(PresaClient *client);
void presa_bytes_free(PresaBytes bytes);
void presa_string_free(char *string);
#endif
