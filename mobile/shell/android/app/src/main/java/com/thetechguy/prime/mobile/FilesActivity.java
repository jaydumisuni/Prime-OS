package com.thetechguy.prime.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.RadialGradient;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.text.Editable;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.io.FileNotFoundException;
import java.text.DateFormat;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Touch-native, permission-scoped Prime Files surface for Prime Mobile. */
public final class FilesActivity extends Activity {
    private static final int REQUEST_TREE = 7001;
    private static final String PREFS = "prime_files_mobile";
    private static final String PREF_TREE = "persisted_tree_uri";

    private static final int WHITE = Color.rgb(237, 244, 255);
    private static final int MUTED = Color.rgb(174, 192, 220);

    private final ExecutorService io = Executors.newSingleThreadExecutor();
    private final ArrayDeque<NavState> backStack = new ArrayDeque<>();
    private final List<MobileFileCatalog.Entry> entries = new ArrayList<>();

    private AndroidDocumentStore store;
    private Uri currentDocument;
    private String currentLabel = "Storage";
    private int loadGeneration;

    private TextView locationLabel;
    private TextView statusLabel;
    private LinearLayout list;
    private EditText search;
    private TextView backButton;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS);
        getWindow().setStatusBarColor(Color.rgb(7, 17, 37));
        getWindow().setNavigationBarColor(Color.rgb(7, 17, 37));
        buildUi();
        restoreTree();
    }

    @Override protected void onDestroy() {
        io.shutdownNow();
        super.onDestroy();
    }

    @Override public void onBackPressed() {
        if (!backStack.isEmpty()) {
            NavState previous = backStack.removeLast();
            currentDocument = previous.document;
            currentLabel = previous.label;
            loadCurrent();
            return;
        }
        super.onBackPressed();
    }

    private int dp(float value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private TextView text(String content, int sp, int color, boolean strong) {
        TextView view = new TextView(this);
        view.setText(content);
        view.setTextSize(sp);
        view.setTextColor(color);
        view.setIncludeFontPadding(false);
        if (strong) view.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        return view;
    }

    private GradientDrawable glass(int radius, int fill, int stroke) {
        GradientDrawable d = new GradientDrawable();
        d.setShape(GradientDrawable.RECTANGLE);
        d.setColor(fill);
        d.setCornerRadius(dp(radius));
        d.setStroke(dp(1), stroke);
        return d;
    }

    private TextView action(String label, Runnable action) {
        TextView button = text(label, 13, WHITE, true);
        button.setGravity(Gravity.CENTER);
        button.setPadding(dp(10), 0, dp(10), 0);
        button.setBackground(glass(16, Color.argb(62, 31, 58, 101),
                Color.argb(100, 116, 193, 248)));
        button.setClickable(true);
        button.setFocusable(true);
        button.setContentDescription(label);
        button.setOnClickListener(v -> action.run());
        return button;
    }

    private void buildUi() {
        FrameLayout canvas = new FrameLayout(this);
        canvas.setFitsSystemWindows(true);
        canvas.addView(new FilesBackdrop(this), new FrameLayout.LayoutParams(-1, -1));
        setContentView(canvas);

        LinearLayout body = new LinearLayout(this);
        body.setOrientation(LinearLayout.VERTICAL);
        body.setPadding(dp(16), dp(16), dp(16), dp(14));
        canvas.addView(body, new FrameLayout.LayoutParams(-1, -1));

        LinearLayout header = new LinearLayout(this);
        header.setGravity(Gravity.CENTER_VERTICAL);
        body.addView(header, new LinearLayout.LayoutParams(-1, dp(48)));

        backButton = action("Back", this::goBack);
        header.addView(backButton, new LinearLayout.LayoutParams(dp(72), dp(42)));

        TextView title = text("Prime Files", 21, WHITE, true);
        LinearLayout.LayoutParams titleParams = new LinearLayout.LayoutParams(0, -2, 1f);
        titleParams.leftMargin = dp(12);
        header.addView(title, titleParams);

        TextView storage = action("Storage", this::chooseTree);
        header.addView(storage, new LinearLayout.LayoutParams(dp(92), dp(42)));

        locationLabel = text("No storage location selected", 13, MUTED, false);
        locationLabel.setSingleLine(true);
        locationLabel.setEllipsize(TextUtils.TruncateAt.MIDDLE);
        LinearLayout.LayoutParams loc = new LinearLayout.LayoutParams(-1, dp(28));
        loc.topMargin = dp(8);
        body.addView(locationLabel, loc);

        search = new EditText(this);
        search.setSingleLine(true);
        search.setTextSize(15);
        search.setTextColor(WHITE);
        search.setHintTextColor(MUTED);
        search.setHint("Search this folder");
        search.setPadding(dp(14), 0, dp(14), 0);
        search.setBackground(glass(16, Color.argb(78, 24, 46, 82),
                Color.argb(90, 116, 193, 248)));
        LinearLayout.LayoutParams searchParams = new LinearLayout.LayoutParams(-1, dp(50));
        searchParams.topMargin = dp(5);
        body.addView(search, searchParams);
        search.addTextChangedListener(new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
            @Override public void onTextChanged(CharSequence s, int start, int before, int count) {
                renderEntries();
            }
            @Override public void afterTextChanged(Editable s) {}
        });

        LinearLayout actions = new LinearLayout(this);
        actions.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams actionsParams = new LinearLayout.LayoutParams(-1, dp(46));
        actionsParams.topMargin = dp(9);
        body.addView(actions, actionsParams);
        addEqual(actions, action("New folder", () -> promptCreate(true)), 0);
        addEqual(actions, action("New file", () -> promptCreate(false)), dp(6));
        addEqual(actions, action("Refresh", this::loadCurrent), dp(6));

        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setVerticalScrollBarEnabled(false);
        LinearLayout.LayoutParams scrollParams = new LinearLayout.LayoutParams(-1, 0, 1f);
        scrollParams.topMargin = dp(10);
        body.addView(scroll, scrollParams);

        list = new LinearLayout(this);
        list.setOrientation(LinearLayout.VERTICAL);
        scroll.addView(list, new ScrollView.LayoutParams(-1, -2));

        statusLabel = text("Choose a storage location to begin.", 11, MUTED, false);
        statusLabel.setGravity(Gravity.CENTER_HORIZONTAL);
        LinearLayout.LayoutParams statusParams = new LinearLayout.LayoutParams(-1, -2);
        statusParams.topMargin = dp(9);
        body.addView(statusLabel, statusParams);
    }

    private void addEqual(LinearLayout row, View view, int left) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(0, -1, 1f);
        params.leftMargin = left;
        row.addView(view, params);
    }

    private void goBack() {
        onBackPressed();
    }

    private void chooseTree() {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION
                | Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
                | Intent.FLAG_GRANT_PREFIX_URI_PERMISSION);
        startActivityForResult(intent, REQUEST_TREE);
    }

    @Override protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQUEST_TREE || resultCode != RESULT_OK || data == null) return;
        Uri tree = data.getData();
        if (tree == null) return;
        int take = data.getFlags() & (Intent.FLAG_GRANT_READ_URI_PERMISSION
                | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
        try {
            getContentResolver().takePersistableUriPermission(tree, take);
        } catch (SecurityException error) {
            showError("This storage provider did not grant persistent access.");
            return;
        }
        getSharedPreferences(PREFS, MODE_PRIVATE)
                .edit().putString(PREF_TREE, tree.toString()).apply();
        bindTree(tree);
    }

    private void restoreTree() {
        SharedPreferences preferences = getSharedPreferences(PREFS, MODE_PRIVATE);
        String raw = preferences.getString(PREF_TREE, null);
        if (raw == null || raw.isBlank()) {
            renderEmpty("Choose Storage to grant a location. Prime Files never assumes broad phone storage access.");
            return;
        }
        try {
            bindTree(Uri.parse(raw));
        } catch (RuntimeException error) {
            preferences.edit().remove(PREF_TREE).apply();
            renderEmpty("The previous storage grant is no longer valid. Choose Storage again.");
        }
    }

    private void bindTree(Uri tree) {
        store = new AndroidDocumentStore(getContentResolver(), tree);
        currentDocument = store.rootDocument();
        currentLabel = "Storage";
        backStack.clear();
        search.setText("");
        loadCurrent();
    }

    private void loadCurrent() {
        AndroidDocumentStore bound = store;
        Uri parent = currentDocument;
        if (bound == null || parent == null) {
            renderEmpty("Choose Storage to grant a location.");
            return;
        }
        final int generation = ++loadGeneration;
        statusLabel.setText("Reading provider…");
        io.execute(() -> {
            try {
                List<MobileFileCatalog.Entry> loaded = bound.list(parent);
                runOnUiThread(() -> {
                    if (generation != loadGeneration || isFinishing()) return;
                    entries.clear();
                    entries.addAll(loaded);
                    locationLabel.setText(currentLabel);
                    backButton.setText(backStack.isEmpty() ? "Close" : "Back");
                    statusLabel.setText(loaded.size() >= MobileFileCatalog.MAX_VISIBLE_ENTRIES
                            ? "Showing first " + MobileFileCatalog.MAX_VISIBLE_ENTRIES + " items"
                            : loaded.size() + (loaded.size() == 1 ? " item" : " items"));
                    renderEntries();
                });
            } catch (FileNotFoundException | SecurityException error) {
                runOnUiThread(() -> {
                    if (generation != loadGeneration || isFinishing()) return;
                    getSharedPreferences(PREFS, MODE_PRIVATE).edit().remove(PREF_TREE).apply();
                    store = null;
                    currentDocument = null;
                    backStack.clear();
                    renderEmpty("Storage permission is unavailable. Choose Storage to reconnect.");
                });
            } catch (RuntimeException error) {
                runOnUiThread(() -> {
                    if (generation != loadGeneration || isFinishing()) return;
                    renderEmpty("This provider could not list the current folder.");
                });
            }
        });
    }

    private void renderEntries() {
        if (list == null) return;
        list.removeAllViews();
        String term = search.getText() == null ? "" : search.getText().toString();
        List<MobileFileCatalog.Entry> visible = MobileFileCatalog.sortAndFilter(entries, term);
        if (store == null) {
            renderEmpty("Choose Storage to grant a location.");
            return;
        }
        if (visible.isEmpty()) {
            TextView empty = text(term.isBlank() ? "This folder is empty." : "No matching items.",
                    14, MUTED, false);
            empty.setGravity(Gravity.CENTER);
            empty.setPadding(dp(8), dp(40), dp(8), dp(20));
            list.addView(empty, new LinearLayout.LayoutParams(-1, -2));
            return;
        }

        for (MobileFileCatalog.Entry entry : visible) {
            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.VERTICAL);
            row.setPadding(dp(14), dp(12), dp(14), dp(11));
            row.setBackground(glass(15, Color.argb(48, 35, 64, 109),
                    Color.argb(48, 124, 196, 248)));
            LinearLayout.LayoutParams rowParams = new LinearLayout.LayoutParams(-1, -2);
            rowParams.bottomMargin = dp(7);
            list.addView(row, rowParams);

            TextView name = text((entry.directory ? "▸  " : "•  ") + entry.name, 15, WHITE, true);
            name.setSingleLine(true);
            name.setEllipsize(TextUtils.TruncateAt.END);
            row.addView(name, new LinearLayout.LayoutParams(-1, -2));

            String detail = entry.directory ? "Folder"
                    : MobileFileCatalog.sizeLabel(entry.size) + "  ·  " + entry.mimeType;
            if (entry.modified > 0) {
                detail += "  ·  " + DateFormat.getDateTimeInstance(
                        DateFormat.SHORT, DateFormat.SHORT).format(new Date(entry.modified));
            }
            TextView meta = text(detail, 11, MUTED, false);
            meta.setSingleLine(true);
            meta.setEllipsize(TextUtils.TruncateAt.END);
            LinearLayout.LayoutParams metaParams = new LinearLayout.LayoutParams(-1, -2);
            metaParams.topMargin = dp(5);
            row.addView(meta, metaParams);

            row.setClickable(true);
            row.setFocusable(true);
            row.setContentDescription((entry.directory ? "Open folder " : "Open file ") + entry.name);
            row.setOnClickListener(v -> openEntry(entry));
            row.setOnLongClickListener(v -> {
                showEntryMenu(v, entry);
                return true;
            });
        }
    }

    private void openEntry(MobileFileCatalog.Entry entry) {
        Uri uri = Uri.parse(entry.uri);
        if (entry.directory) {
            backStack.addLast(new NavState(currentDocument, currentLabel));
            currentDocument = uri;
            currentLabel = entry.name;
            search.setText("");
            loadCurrent();
            return;
        }
        Intent intent = new Intent(Intent.ACTION_VIEW);
        intent.setDataAndType(uri, entry.mimeType);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        intent.setClipData(ClipData.newRawUri(entry.name, uri));
        try {
            startActivity(intent);
        } catch (RuntimeException error) {
            Toast.makeText(this, "No qualified app can open this file.", Toast.LENGTH_SHORT).show();
        }
    }

    private void showEntryMenu(View anchor, MobileFileCatalog.Entry entry) {
        PopupMenu menu = new PopupMenu(this, anchor);
        menu.getMenu().add("Rename");
        menu.getMenu().add("Delete");
        if (!entry.directory) menu.getMenu().add("Open");
        menu.setOnMenuItemClickListener(item -> {
            String title = item.getTitle().toString();
            if ("Rename".equals(title)) promptRename(entry);
            else if ("Delete".equals(title)) confirmDelete(entry);
            else if ("Open".equals(title)) openEntry(entry);
            return true;
        });
        menu.show();
    }

    private void promptCreate(boolean folder) {
        if (store == null || currentDocument == null) {
            showError("Choose a storage location first.");
            return;
        }
        promptName(folder ? "New folder" : "New file",
                "",
                folder ? "Folder name" : "File name",
                name -> performCreate(folder, name));
    }

    private void performCreate(boolean folder, String name) {
        if (!MobileFileCatalog.validDisplayName(name)) {
            showError("Use a normal file name without path separators.");
            return;
        }
        AndroidDocumentStore bound = store;
        Uri parent = currentDocument;
        statusLabel.setText(folder ? "Creating folder…" : "Creating file…");
        io.execute(() -> {
            try {
                if (folder) bound.createFolder(parent, name);
                else bound.createFile(parent, name);
                runOnUiThread(this::loadCurrent);
            } catch (Exception error) {
                runOnUiThread(() -> showError("This provider refused the create operation."));
            }
        });
    }

    private void promptRename(MobileFileCatalog.Entry entry) {
        promptName("Rename", entry.name, "Name", name -> {
            if (!MobileFileCatalog.validDisplayName(name)) {
                showError("Use a normal file name without path separators.");
                return;
            }
            AndroidDocumentStore bound = store;
            Uri uri = Uri.parse(entry.uri);
            statusLabel.setText("Renaming…");
            io.execute(() -> {
                try {
                    bound.rename(uri, name);
                    runOnUiThread(this::loadCurrent);
                } catch (Exception error) {
                    runOnUiThread(() -> showError("This provider refused the rename."));
                }
            });
        });
    }

    private interface NameAction {
        void run(String name);
    }

    private void promptName(
            String title, String initial, String hint, NameAction action) {
        EditText field = new EditText(this);
        field.setSingleLine(true);
        field.setHint(hint);
        field.setText(initial == null ? "" : initial);
        field.setSelectAllOnFocus(true);

        int pad = dp(18);
        FrameLayout holder = new FrameLayout(this);
        holder.setPadding(pad, 0, pad, 0);
        holder.addView(field, new FrameLayout.LayoutParams(-1, dp(56)));

        new AlertDialog.Builder(this)
                .setTitle(title)
                .setView(holder)
                .setNegativeButton("Cancel", null)
                .setPositiveButton("Save", (dialog, which) ->
                        action.run(field.getText() == null ? "" : field.getText().toString()))
                .show();
        field.requestFocus();
        field.postDelayed(() ->
                ((InputMethodManager) getSystemService(INPUT_METHOD_SERVICE))
                        .showSoftInput(field, InputMethodManager.SHOW_IMPLICIT), 120L);
    }

    private void confirmDelete(MobileFileCatalog.Entry entry) {
        new AlertDialog.Builder(this)
                .setTitle("Delete " + entry.name + "?")
                .setMessage("The selected storage provider controls whether recovery or trash is available.")
                .setNegativeButton("Cancel", null)
                .setPositiveButton("Delete", (dialog, which) -> performDelete(entry))
                .show();
    }

    private void performDelete(MobileFileCatalog.Entry entry) {
        AndroidDocumentStore bound = store;
        Uri uri = Uri.parse(entry.uri);
        statusLabel.setText("Deleting…");
        io.execute(() -> {
            try {
                bound.delete(uri);
                runOnUiThread(this::loadCurrent);
            } catch (Exception error) {
                runOnUiThread(() -> showError("This provider refused the delete operation."));
            }
        });
    }

    private void renderEmpty(String message) {
        if (list == null) return;
        entries.clear();
        list.removeAllViews();
        locationLabel.setText(store == null ? "No storage location selected" : currentLabel);
        backButton.setText(backStack.isEmpty() ? "Close" : "Back");

        TextView empty = text(message, 14, MUTED, false);
        empty.setGravity(Gravity.CENTER);
        empty.setPadding(dp(18), dp(52), dp(18), dp(28));
        list.addView(empty, new LinearLayout.LayoutParams(-1, -2));
        statusLabel.setText(store == null ? "Scoped storage only" : "Provider unavailable");
    }

    private void showError(String message) {
        statusLabel.setText(message);
        Toast.makeText(this, message, Toast.LENGTH_SHORT).show();
    }

    private static final class NavState {
        final Uri document;
        final String label;

        NavState(Uri document, String label) {
            this.document = document;
            this.label = label;
        }
    }

    private static final class FilesBackdrop extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);

        FilesBackdrop(Activity context) {
            super(context);
            setLayerType(View.LAYER_TYPE_SOFTWARE, null);
        }

        @Override protected void onDraw(Canvas canvas) {
            float w = getWidth(), h = getHeight();
            paint.setShader(new LinearGradient(0, 0, w, h,
                    new int[]{0xff071125,0xff10264b,0xff160d32,0xff080e22},
                    new float[]{0f,0.42f,0.76f,1f}, Shader.TileMode.CLAMP));
            canvas.drawRect(0,0,w,h,paint);

            paint.setShader(new RadialGradient(w*0.88f,h*0.18f,w*0.8f,
                    new int[]{0x66519ecb,0x124b7dde,0x0014243b},
                    null,Shader.TileMode.CLAMP));
            canvas.drawCircle(w*0.88f,h*0.18f,w*0.8f,paint);

            paint.setShader(new RadialGradient(w*0.12f,h*0.88f,w*0.65f,
                    new int[]{0x554b27ad,0x003f247e},
                    null,Shader.TileMode.CLAMP));
            canvas.drawCircle(w*0.12f,h*0.88f,w*0.65f,paint);
            paint.setShader(null);
        }
    }
}
