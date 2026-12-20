# Prime Mobile AOSP platform integration.
# Include only from an authorized complete AOSP product target.

LOCAL_PATH := $(call my-dir)

PRODUCT_PACKAGES += PrimeMobileShell

# The Android/Bionic Core ELF is built from the repository Cargo workspace and
# staged before the AOSP image build. No binary is committed to source.
PRIME_MOBILE_CORE_PREBUILT := $(LOCAL_PATH)/../../core-android/prebuilt/$(TARGET_ARCH)/prime-mobile-core-android
ifeq ($(wildcard $(PRIME_MOBILE_CORE_PREBUILT)),)
$(error Prime Mobile Core prebuilt missing: $(PRIME_MOBILE_CORE_PREBUILT))
endif

PRODUCT_COPY_FILES += \
    $(PRIME_MOBILE_CORE_PREBUILT):$(TARGET_COPY_OUT_SYSTEM_EXT)/bin/prime-mobile-core-android \
    $(LOCAL_PATH)/init/prime-mobile-core.rc:$(TARGET_COPY_OUT_SYSTEM_EXT)/etc/init/prime-mobile-core.rc

SYSTEM_EXT_PRIVATE_SEPOLICY_DIRS += \
    $(LOCAL_PATH)/sepolicy/system_ext/private
