// The Rust core (crates/sandiq-mobile): a method and JSON in, JSON out.
// The result goes back through sandiq_free.
char *sandiq_call(const char *method, const char *json);
void sandiq_free(char *result);
