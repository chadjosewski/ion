struct PinnedLibrary {
    const wchar_t *name;
    const char *sha256;
};
static const PinnedLibrary PINNED_LIBRARIES[] = {
    {L"libomp.dll", "a12116ba72d1d6820407cf30be23da04ce79d6bb8a71a5ee71759c5a1faa6f1c"},
    {L"ggml-base.dll", "3a0399fa51102a86824255beda9d021ea7e8cd2bd8ca448a43a9a80aa4829290"},
    {L"ggml.dll", "06dfdff8b7b834c757ec5b5411abfc0f732604fb595eaaffbdc6da563523e8a1"},
    {L"llama.dll", "211b91d86e67c49f12eb97992b45ae4c2fc797d6edab48637835a877c808890e"},
    {L"llama-common.dll", "0898e517843e4478b5178621dc878552b4d40a4d47d7b6f1775e7897f4e2344e"},
};
