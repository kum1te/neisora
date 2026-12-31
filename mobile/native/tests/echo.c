// Host-only transport fixture. Echo raw bytes from a second thread to exercise JNI.
#include "../neisora.h"
#include <pthread.h>
#include <stdlib.h>

static NeisoraPublish send_event;
struct event { const char *data; size_t length; };

static void *send_from_worker(void *arg) {
    struct event *event = arg;
    send_event((const uint8_t *)event->data, event->length);
    return NULL;
}

static void echo(const char *data, size_t length) {
    pthread_t worker;
    struct event message = {data, length};
    if (pthread_create(&worker, NULL, send_from_worker, &message)) abort();
    if (pthread_join(worker, NULL)) abort();
}

int32_t neisora_mobile_run(const uint8_t *root, size_t length,
                           NeisoraServe serve, NeisoraPublish publish) {
    if (!root || !length) return 1;
    send_event = publish;
    return serve(echo);
}
