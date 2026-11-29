package chulch.packs;

import java.io.IOException;
import java.nio.file.*;
import java.util.*;

public final class SharedFolder {
    private static final java.util.concurrent.atomic.AtomicBoolean REPORTED = new java.util.concurrent.atomic.AtomicBoolean();
    public static DirectoryStream<Path> newDirectoryStream(Path directory) throws IOException {
        if (!directory.toAbsolutePath().normalize().equals(Path.of("resourcepacks").toAbsolutePath().normalize()))
            return Files.newDirectoryStream(directory);
        List<Path> packs = new ArrayList<>();
        Set<String> names = new HashSet<>();
        try (var local = Files.newDirectoryStream(directory)) {
            for (Path path : local) {
                packs.add(path);
                names.add(path.getFileName().toString().toLowerCase(Locale.ROOT));
            }
        }
        int localCount = packs.size();
        for (String line : Files.readAllLines(Path.of(System.getProperty("chulch.resourcePackList")))) {
            Path path = Path.of(line);
            if (Files.isRegularFile(path, LinkOption.NOFOLLOW_LINKS)
                    && names.add(path.getFileName().toString().toLowerCase(Locale.ROOT))) packs.add(path);
        }
        if (REPORTED.compareAndSet(false, true))
            System.err.println("chulch: discovered " + (packs.size() - localCount) + " public resource packs directly");
        return new DirectoryStream<>() {
            private boolean consumed;
            public Iterator<Path> iterator() {
                if (consumed) throw new IllegalStateException("Directory stream already consumed");
                consumed = true;
                return Collections.unmodifiableList(packs).iterator();
            }
            public void close() { consumed = true; }
        };
    }
}
