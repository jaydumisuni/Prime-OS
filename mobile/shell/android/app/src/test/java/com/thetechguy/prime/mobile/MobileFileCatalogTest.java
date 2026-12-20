package com.thetechguy.prime.mobile;

import org.junit.Test;

import java.util.Arrays;
import java.util.List;

import static org.junit.Assert.*;

public final class MobileFileCatalogTest {
    @Test public void directoriesComeFirstAndSearchIsCaseInsensitive() {
        List<MobileFileCatalog.Entry> input = Arrays.asList(
                new MobileFileCatalog.Entry(
                        "content://b", "zeta.txt", "text/plain", 12, 0, 0, false),
                new MobileFileCatalog.Entry(
                        "content://a", "Photos", AndroidDocumentStore.DIRECTORY_MIME,
                        -1, 0, 0, true),
                new MobileFileCatalog.Entry(
                        "content://c", "Alpha.md", "text/plain", 7, 0, 0, false));
        List<MobileFileCatalog.Entry> all = MobileFileCatalog.sortAndFilter(input, "");
        assertEquals("Photos", all.get(0).name);
        assertEquals("Alpha.md", all.get(1).name);
        assertEquals("zeta.txt", all.get(2).name);
        assertEquals(1, MobileFileCatalog.sortAndFilter(input, "ALPHA").size());
    }

    @Test public void namesRejectTraversalAndSeparators() {
        assertTrue(MobileFileCatalog.validDisplayName("notes.txt"));
        assertFalse(MobileFileCatalog.validDisplayName("../notes"));
        assertFalse(MobileFileCatalog.validDisplayName("a/b"));
        assertFalse(MobileFileCatalog.validDisplayName("a\\b"));
        assertFalse(MobileFileCatalog.validDisplayName(" "));
        assertFalse(MobileFileCatalog.validDisplayName("."));
    }

    @Test public void sizeLabelsAreStable() {
        assertEquals("0 B", MobileFileCatalog.sizeLabel(0));
        assertEquals("1.00 KB", MobileFileCatalog.sizeLabel(1024));
        assertEquals("1.00 MB", MobileFileCatalog.sizeLabel(1024L * 1024L));
        assertEquals("Size unavailable", MobileFileCatalog.sizeLabel(-1));
    }

    @Test public void mimeInferenceStaysBounded() {
        assertEquals("text/plain", AndroidDocumentStore.mimeForName("readme.md"));
        assertEquals("image/png", AndroidDocumentStore.mimeForName("x.PNG"));
        assertEquals("application/octet-stream",
                AndroidDocumentStore.mimeForName("blob.bin"));
    }
}
