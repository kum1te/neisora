#include <jni.h>
#include <stdatomic.h>
#include "../neisora.h"

// The Rust backend and the Java application class live for the process.
static JavaVM *vm;
static jclass backend;
static jmethodID next_command, on_event;
static atomic_flag started = ATOMIC_FLAG_INIT;

static int32_t serve(NeisoraDispatch dispatch) {
    JNIEnv *env;
    if ((*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK) return 1;
    for (;;) {
        jbyteArray message = (*env)->CallStaticObjectMethod(env, backend, next_command);
        if ((*env)->ExceptionCheck(env)) return 1;
        if (!message) return 0;
        jsize size = (*env)->GetArrayLength(env, message);
        if (size > 0 && size <= 65536) {
            jbyte *data = (*env)->GetByteArrayElements(env, message, NULL);
            if (!data) return 1;
            dispatch((const char *)data, (size_t)size);
            (*env)->ReleaseByteArrayElements(env, message, data, JNI_ABORT);
        }
        (*env)->DeleteLocalRef(env, message);
    }
}

static void publish(const uint8_t *bytes, size_t length) {
    if (length > INT32_MAX) return;
    JNIEnv *env;
    jint result = (*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6);
    if (result == JNI_EDETACHED) {
#ifdef __ANDROID__
        if ((*vm)->AttachCurrentThread(vm, &env, NULL) != JNI_OK) return;
#else
        if ((*vm)->AttachCurrentThread(vm, (void **)&env, NULL) != JNI_OK) return;
#endif
    } else if (result != JNI_OK) return;
    jbyteArray message = (*env)->NewByteArray(env, (jsize)length);
    if (message) {
        (*env)->SetByteArrayRegion(env, message, 0, (jsize)length, (const jbyte *)bytes);
        if (!(*env)->ExceptionCheck(env))
            (*env)->CallStaticVoidMethod(env, backend, on_event, message);
        (*env)->DeleteLocalRef(env, message);
    }
    // Exceptions may not unwind through a Rust worker or print event contents.
    if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
    if (result == JNI_EDETACHED) (*vm)->DetachCurrentThread(vm);
}

JNIEXPORT jint JNICALL Java_local_kumite_vesper_NativePlayer_run(
    JNIEnv *env, jclass type, jbyteArray root) {
    if (!root || atomic_flag_test_and_set(&started)) return 1;
    jsize size = (*env)->GetArrayLength(env, root);
    if (size < 1 || size > 4096 || (*env)->GetJavaVM(env, &vm) != JNI_OK) return 1;
    uint8_t path[4096];
    (*env)->GetByteArrayRegion(env, root, 0, size, (jbyte *)path);
    if ((*env)->ExceptionCheck(env)) return 1;
    backend = (*env)->NewGlobalRef(env, type);
    if (!backend) return 1;
    next_command = (*env)->GetStaticMethodID(env, type, "nextCommand", "()[B");
    if (!next_command) return 1;
    on_event = (*env)->GetStaticMethodID(env, type, "onEvent", "([B)V");
    if (!on_event) return 1;
    return neisora_mobile_run(path, (size_t)size, serve, publish);
}
