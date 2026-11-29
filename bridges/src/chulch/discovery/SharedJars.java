package chulch.discovery;

import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

final class SharedJars {
    static List<Path> selected() {
        String manifest = System.getProperty("chulch.modList");
        if (manifest == null) return List.of();
        try {
            var paths = Files.readAllLines(Path.of(manifest)).stream().map(Path::of).toList();
            System.out.println("[chulch] Discovering " + paths.size() + " shared mod JARs");
            return paths;
        } catch (IOException e) {
            throw new UncheckedIOException("Cannot read the chulch mod list", e);
        }
    }
}
