// Probe a FreeType-compatible SDK directly. No fontconfig, aliases or RHF files.
// cc tests/hft-freetype.c $(pkg-config --cflags --libs freetype2) -o /tmp/hft-ft
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_OUTLINE_H
#include <stdio.h>

int main(int argc, char **argv) {
    FT_Library lib;
    int major, minor, patch, failed = 0;
    if (argc < 2 || FT_Init_FreeType(&lib)) return 2;
    FT_Library_Version(lib, &major, &minor, &patch);
    printf("FreeType %d.%d.%d\n", major, minor, patch);
    for (int i = 1; i < argc; ++i) {
        FT_Face face;
        FT_Error error = FT_New_Face(lib, argv[i], 0, &face);
        if (error) {
            printf("%s open_error=%d%s\n", argv[i], error,
                   error == FT_Err_Unknown_File_Format ? " unknown_format" : "");
            failed = 1;
            continue;
        }
        int outlines = 0;
        for (FT_Long gid = 0; gid < face->num_glyphs; ++gid) {
            if (FT_Load_Glyph(face, (FT_UInt)gid, FT_LOAD_NO_SCALE | FT_LOAD_NO_BITMAP))
                continue;
            FT_GlyphSlot slot = face->glyph;
            if (slot->format == FT_GLYPH_FORMAT_OUTLINE &&
                slot->outline.n_contours > 0 && !FT_Outline_Check(&slot->outline))
                ++outlines;
        }
        printf("%s outlines=%d glyphs=%ld\n", argv[i], outlines, face->num_glyphs);
        if (outlines < 2350) failed = 1;
        FT_Done_Face(face);
    }
    FT_Done_FreeType(lib);
    return failed;
}
