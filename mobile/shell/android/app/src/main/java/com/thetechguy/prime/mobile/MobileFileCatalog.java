package com.thetechguy.prime.mobile;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;

/** Dependency-free file-entry sorting/filtering and safe display helpers. */
public final class MobileFileCatalog {
    private MobileFileCatalog() {}

    public static final int MAX_VISIBLE_ENTRIES = 512;

    public static final class Entry {
        public final String uri;
        public final String name;
        public final String mimeType;
        public final long size;
        public final long modified;
        public final int flags;
        public final boolean directory;

        public Entry(String uri, String name, String mimeType, long size,
                     long modified, int flags, boolean directory) {
            this.uri = uri;
            this.name = name == null || name.isBlank() ? "Unnamed" : name;
            this.mimeType = mimeType == null || mimeType.isBlank()
                    ? "application/octet-stream" : mimeType;
            this.size = Math.max(-1L, size);
            this.modified = Math.max(0L, modified);
            this.flags = flags;
            this.directory = directory;
        }
    }

    public static List<Entry> sortAndFilter(List<Entry> source, String query) {
        if (source == null || source.isEmpty()) return Collections.emptyList();
        String needle = query == null ? "" : query.trim().toLowerCase(Locale.ROOT);
        List<Entry> result = new ArrayList<>();
        for (Entry entry : source) {
            if (entry == null) continue;
            if (!needle.isEmpty() &&
                    !entry.name.toLowerCase(Locale.ROOT).contains(needle)) continue;
            result.add(entry);
            if (result.size() >= MAX_VISIBLE_ENTRIES) break;
        }
        result.sort(Comparator
                .comparing((Entry e) -> !e.directory)
                .thenComparing(e -> e.name.toLowerCase(Locale.ROOT))
                .thenComparing(e -> e.uri));
        return result;
    }

    public static boolean validDisplayName(String name) {
        if (name == null) return false;
        String value = name.trim();
        if (value.isEmpty() || value.length() > 255 ||
                ".".equals(value) || "..".equals(value)) return false;
        for (int i = 0; i < value.length(); i++) {
            char c = value.charAt(i);
            if (c == '/' || c == '\\' || c == '\0' || c == '\r' || c == '\n') return false;
        }
        return true;
    }

    public static String sizeLabel(long bytes) {
        if (bytes < 0) return "Size unavailable";
        if (bytes < 1024) return bytes + " B";
        final String[] units = {"KB", "MB", "GB", "TB"};
        double value = bytes;
        int unit = -1;
        do {
            value /= 1024.0;
            unit++;
        } while (value >= 1024.0 && unit < units.length - 1);
        if (value >= 100.0) return Math.round(value) + " " + units[unit];
        if (value >= 10.0) return String.format(Locale.ROOT, "%.1f %s", value, units[unit]);
        return String.format(Locale.ROOT, "%.2f %s", value, units[unit]);
    }
}
