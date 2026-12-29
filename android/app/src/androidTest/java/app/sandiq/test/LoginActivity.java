package app.sandiq.test;

import android.app.Activity;
import android.os.Bundle;
import android.text.InputType;
import android.view.autofill.AutofillManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;

/** A login form of some other app. Java: its process has no Kotlin library. */
public class LoginActivity extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout form = new LinearLayout(this);
        form.setOrientation(LinearLayout.VERTICAL);
        form.setFitsSystemWindows(true);
        form.setPadding(48, 200, 48, 48);
        form.addView(field("Почта", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS));
        form.addView(field("Секрет", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD));
        Button enter = new Button(this);
        enter.setText("Войти");
        enter.setOnClickListener(v -> {
            getSystemService(AutofillManager.class).commit();
            finish();
        });
        form.addView(enter);
        setContentView(form);
    }

    private EditText field(String hint, int type) {
        EditText e = new EditText(this);
        e.setHint(hint);
        e.setContentDescription(hint);
        e.setInputType(type);
        return e;
    }
}
