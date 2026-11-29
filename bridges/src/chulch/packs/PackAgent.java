package chulch.packs;

import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.util.Map;
import java.util.Set;
import jdk.internal.org.objectweb.asm.*;

/** Extend only the client pack folder enumeration in the supported Minecraft versions. */
public final class PackAgent {
    public static void premain(String unused, Instrumentation instrumentation) {
        instrumentation.redefineModule(Object.class.getModule(), Set.of(),
                Map.of("jdk.internal.org.objectweb.asm", Set.of(PackAgent.class.getModule())),
                Map.of(), Set.of(), Map.of());
        instrumentation.addTransformer(new Finder());
    }

    private static final class Finder implements ClassFileTransformer {
        private static final Set<String> TARGETS = Set.of(
                "akf", "atk", "net/minecraft/class_3279",
                "net/minecraft/resource/FileResourcePackProvider",
                "net/minecraft/server/packs/repository/FolderRepositorySource");

        public byte[] transform(ClassLoader loader, String name, Class<?> type,
                                ProtectionDomain domain, byte[] original) {
            if (name == null || !TARGETS.contains(name)) return null;
            ClassReader reader = new ClassReader(original);
            ClassWriter writer = new ClassWriter(reader, 0);
            int[] changes = {0};
            reader.accept(new ClassVisitor(Opcodes.ASM8, writer) {
                @Override
                public MethodVisitor visitMethod(int access, String method, String desc,
                                                 String signature, String[] exceptions) {
                    MethodVisitor visitor = super.visitMethod(access, method, desc, signature, exceptions);
                    if ((access & Opcodes.ACC_STATIC) == 0 || !desc.startsWith("(Ljava/nio/file/Path;")
                            || !desc.endsWith("Ljava/util/function/BiConsumer;)V")) return visitor;
                    return new MethodVisitor(Opcodes.ASM8, visitor) {
                        @Override
                        public void visitMethodInsn(int op, String owner, String called, String descriptor, boolean itf) {
                            if (op == Opcodes.INVOKESTATIC && owner.equals("java/nio/file/Files")
                                    && called.equals("newDirectoryStream")
                                    && descriptor.equals("(Ljava/nio/file/Path;)Ljava/nio/file/DirectoryStream;")) {
                                owner = "chulch/packs/SharedFolder";
                                changes[0]++;
                            }
                            super.visitMethodInsn(op, owner, called, descriptor, itf);
                        }
                    };
                }
            }, 0);
            if (changes[0] == 1) return writer.toByteArray();
            System.err.println("chulch: unsupported resource pack discovery method in " + name);
            return null;
        }
    }
}
