import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
AOSP = ROOT / "mobile/rom/aosp"

class PlatformIntegrationTests(unittest.TestCase):
    def test_init_service_is_persistent_late_and_not_permissive(self):
        text = (AOSP / "init/prime-mobile-core.rc").read_text()
        self.assertIn("service prime_mobile_core /system_ext/bin/prime-mobile-core-android", text)
        self.assertIn("class late_start", text)
        self.assertIn("disabled", text)
        self.assertIn("restart_period 5", text)
        self.assertIn("on property:sys.boot_completed=1", text)
        self.assertIn("start prime_mobile_core", text)
        self.assertRegex(text, r"socket prime_mobile_core stream\+listen 0660 system everybody(?:\n|$)")
        self.assertNotIn("u:object_r:prime_mobile_core_socket:s0", text)
        self.assertNotIn("permissive", text.lower())
        self.assertNotIn("0666", text)

    def test_shell_has_specific_domain_and_only_core_socket_edge(self):
        shell = (AOSP / "sepolicy/system_ext/private/prime_mobile_shell.te").read_text()
        seapp = (AOSP / "sepolicy/system_ext/private/seapp_contexts").read_text()
        self.assertIn("type prime_mobile_shell, domain, coredomain;", shell)
        self.assertIn("app_domain(prime_mobile_shell)", shell)
        self.assertIn("unix_socket_connect(prime_mobile_shell, prime_mobile_core, prime_mobile_core)", shell)
        self.assertIn("typeattribute prime_mobile_shell untrusted_app_all;", shell)
        self.assertIn("seinfo=prime_mobile", seapp)
        self.assertIn("name=com.thetechguy.prime.mobile", seapp)
        self.assertNotRegex(shell, r"typeattribute\s+prime_mobile_shell\s+(?:priv_app|system_app)")
        self.assertNotRegex(seapp, r"domain=(?:priv_app|system_app)")


    def test_shell_signer_mapping_is_package_scoped_and_not_platform(self):
        keys = (AOSP / "sepolicy/system_ext/private/keys.conf").read_text()
        mac = (AOSP / "sepolicy/system_ext/private/mac_permissions.xml").read_text()
        self.assertIn("[@PRIME_MOBILE]", keys)
        self.assertIn("$DEFAULT_SYSTEM_DEV_CERTIFICATE/testkey.x509.pem", keys)
        self.assertNotIn("platform.x509.pem", keys.lower())
        self.assertIn('signer signature="@PRIME_MOBILE"', mac)
        self.assertIn('package name="com.thetechguy.prime.mobile"', mac)
        self.assertIn('seinfo value="prime_mobile"', mac)
        self.assertNotIn('seinfo value="platform"', mac)

    def test_core_domain_uses_init_transition_and_no_network_listener_rule(self):
        core = (AOSP / "sepolicy/system_ext/private/prime_mobile_core.te").read_text()
        self.assertIn("init_daemon_domain(prime_mobile_core)", core)
        self.assertIn("type prime_mobile_core, domain, coredomain, mlstrustedsubject;", core)
        self.assertIn("allow init prime_mobile_core:unix_stream_socket listen;", core)
        self.assertIn(
            "type prime_mobile_core_socket, file_type, coredomain_socket, mlstrustedobject;",
            core,
        )
        file_contexts = (AOSP / "sepolicy/system_ext/private/file_contexts").read_text()
        self.assertIn("/dev/socket/prime_mobile_core", file_contexts)
        self.assertIn("u:object_r:prime_mobile_core_socket:s0", file_contexts)
        for forbidden in ("tcp_socket", "udp_socket", "permissive prime_mobile_core"):
            self.assertNotIn(forbidden, core)

    def test_product_fragment_requires_exact_staged_core(self):
        mk = (AOSP / "prime-mobile-platform.mk").read_text()
        self.assertIn("PRODUCT_PACKAGES += PrimeMobileShell", mk)
        self.assertIn("Prime Mobile Core prebuilt missing", mk)
        self.assertIn("TARGET_COPY_OUT_SYSTEM_EXT", mk)
        self.assertIn("SYSTEM_EXT_PRIVATE_SEPOLICY_DIRS", mk)

    def test_lab_cil_inherits_ordinary_app_api_without_broad_core_socket_grant(self):
        cil = (AOSP / "lab/system_ext_prime_policy.cil").read_text()
        self.assertIn("(typetransition init prime_mobile_core_exec process prime_mobile_core)", cil)
        self.assertIn("(typeattributeset mlstrustedsubject (prime_mobile_core))", cil)
        self.assertIn("(roletype object_r prime_mobile_core)", cil)
        self.assertIn("(roletype object_r prime_mobile_shell)", cil)
        self.assertIn("(type prime_mobile_shell_userfaultfd)", cil)
        self.assertIn("(typetransition prime_mobile_shell tmpfs file appdomain_tmpfs)", cil)
        self.assertIn("(allow prime_mobile_shell appdomain_tmpfs (file (read write getattr map execute)))", cil)
        self.assertIn("(allow prime_mobile_shell prime_mobile_shell_userfaultfd (anon_inode (ioctl read create)))", cil)
        self.assertIn('(typetransition prime_mobile_shell prime_mobile_shell anon_inode "[userfaultfd]" prime_mobile_shell_userfaultfd)', cil)
        self.assertIn("(dontaudit init prime_mobile_core (process (noatsecure)))", cil)
        self.assertIn("(allow init prime_mobile_core (unix_stream_socket (listen)))", cil)
        self.assertIn("(allow prime_mobile_shell prime_mobile_core_socket (sock_file (write)))", cil)
        self.assertIn("(typeattributeset mlstrustedobject (prime_mobile_core_socket))", cil)
        self.assertIn("(typeattributeset untrusted_app_all (prime_mobile_shell))", cil)
        self.assertNotIn("(allow untrusted_app_all prime_mobile_core_socket", cil)
        self.assertNotIn("(allow untrusted_app_all prime_mobile_core ", cil)
        self.assertNotIn("(allow domain prime_mobile_core_socket", cil)

if __name__ == "__main__":
    unittest.main()
