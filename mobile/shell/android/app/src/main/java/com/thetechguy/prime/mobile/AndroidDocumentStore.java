package com.thetechguy.prime.mobile;

import android.content.ContentResolver;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;

import java.io.FileNotFoundException;
import java.util.ArrayList;
import java.util.List;

/** Permission-scoped Android DocumentsProvider adapter for Prime Files Mobile. */
public final class AndroidDocumentStore {
    public static final String DIRECTORY_MIME = DocumentsContract.Document.MIME_TYPE_DIR;

    private static final String[] CHILD_COLUMNS = {
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
            DocumentsContract.Document.COLUMN_FLAGS
    };

    private final ContentResolver resolver;
    private final Uri treeUri;

    public AndroidDocumentStore(ContentResolver resolver, Uri treeUri) {
        if (resolver == null || treeUri == null) throw new IllegalArgumentException("resolver/tree required");
        this.resolver = resolver;
        this.treeUri = treeUri;
    }

    public Uri treeUri() { return treeUri; }

    public Uri rootDocument() {
        String documentId = DocumentsContract.getTreeDocumentId(treeUri);
        return DocumentsContract.buildDocumentUriUsingTree(treeUri, documentId);
    }

    public List<MobileFileCatalog.Entry> list(Uri parent) throws FileNotFoundException {
        if (parent == null) throw new FileNotFoundException("parent unavailable");
        String parentId = DocumentsContract.getDocumentId(parent);
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentId);
        List<MobileFileCatalog.Entry> result = new ArrayList<>();
        try (Cursor cursor = resolver.query(children, CHILD_COLUMNS, null, null, null)) {
            if (cursor == null) throw new FileNotFoundException("provider returned no cursor");
            int idIx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DOCUMENT_ID);
            int nameIx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DISPLAY_NAME);
            int mimeIx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_MIME_TYPE);
            int sizeIx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_SIZE);
            int modIx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_LAST_MODIFIED);
            int flagsIx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_FLAGS);
            while (cursor.moveToNext() && result.size() < MobileFileCatalog.MAX_VISIBLE_ENTRIES) {
                String id = cursor.getString(idIx);
                if (id == null || id.isBlank()) continue;
                Uri document = DocumentsContract.buildDocumentUriUsingTree(treeUri, id);
                String name = cursor.isNull(nameIx) ? "Unnamed" : cursor.getString(nameIx);
                String mime = cursor.isNull(mimeIx) ? "application/octet-stream" : cursor.getString(mimeIx);
                long size = cursor.isNull(sizeIx) ? -1L : cursor.getLong(sizeIx);
                long modified = cursor.isNull(modIx) ? 0L : cursor.getLong(modIx);
                int flags = cursor.isNull(flagsIx) ? 0 : cursor.getInt(flagsIx);
                result.add(new MobileFileCatalog.Entry(
                        document.toString(), name, mime, size, modified, flags,
                        DIRECTORY_MIME.equals(mime)));
            }
        } catch (SecurityException exception) {
            FileNotFoundException wrapped = new FileNotFoundException("tree permission rejected");
            wrapped.initCause(exception);
            throw wrapped;
        }
        return result;
    }

    public Uri createFolder(Uri parent, String name) throws FileNotFoundException {
        requireName(name);
        Uri created = DocumentsContract.createDocument(resolver, parent, DIRECTORY_MIME, name.trim());
        if (created == null) throw new FileNotFoundException("provider refused folder creation");
        return created;
    }

    public Uri createFile(Uri parent, String name) throws FileNotFoundException {
        requireName(name);
        Uri created = DocumentsContract.createDocument(resolver, parent, mimeForName(name), name.trim());
        if (created == null) throw new FileNotFoundException("provider refused file creation");
        return created;
    }

    public Uri rename(Uri document, String name) throws FileNotFoundException {
        requireName(name);
        Uri renamed = DocumentsContract.renameDocument(resolver, document, name.trim());
        if (renamed == null) throw new FileNotFoundException("provider refused rename");
        return renamed;
    }

    public void delete(Uri document) throws FileNotFoundException {
        if (!DocumentsContract.deleteDocument(resolver, document)) {
            throw new FileNotFoundException("provider refused delete");
        }
    }

    private static void requireName(String name) {
        if (!MobileFileCatalog.validDisplayName(name)) throw new IllegalArgumentException("invalid display name");
    }

    static String mimeForName(String name) {
        String value = name == null ? "" : name.toLowerCase();
        if (value.endsWith(".txt") || value.endsWith(".md") || value.endsWith(".log")) return "text/plain";
        if (value.endsWith(".json")) return "application/json";
        if (value.endsWith(".jpg") || value.endsWith(".jpeg")) return "image/jpeg";
        if (value.endsWith(".png")) return "image/png";
        if (value.endsWith(".pdf")) return "application/pdf";
        return "application/octet-stream";
    }
}
