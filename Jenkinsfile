// Only main and pull requests from this repository may run on our build nodes.
def mayBuild() {
    if (env.CHANGE_ID) {
        return !env.CHANGE_FORK && env.CHANGE_TARGET == 'main'
    }
    return !env.BRANCH_NAME || env.BRANCH_NAME == 'main'
}

pipeline {
    // Only hetzner-node-2 has the key for releases. Pull requests build on any node that is free,
    // and machines of the fleet start when none is.
    agent { label "${env.BRANCH_NAME == 'main' ? 'hetzner-node-2' : 'hetzner-node-2 || built-in || mac-node-1 || ec2-fleet'}" }

    options {
        timestamps()
        skipDefaultCheckout(true)
        disableConcurrentBuilds()
        parallelsAlwaysFailFast()
        buildDiscarder(logRotator(numToKeepStr: '15', artifactNumToKeepStr: '5'))
        timeout(time: 90, unit: 'MINUTES')
    }

    triggers {
        pollSCM('H/5 * * * *')
    }

    stages {
        stage('Checkout') {
            when { expression { mayBuild() } }
            steps {
                deleteDir()
                checkout scm
                script {
                    // Empty if the program is the same as in the last release.
                    env.VERSION = env.BRANCH_NAME == 'main' ? sh(script: 'python3 ci/release.py next', returnStdout: true).trim() : ''
                }
            }
        }
        stage('Build') {
            when { expression { mayBuild() } }
            parallel {
                stage('Tests') {
                    steps {
                        sh './ci/jenkins-build.sh'
                    }
                }
                stage('Release build') {
                    when { branch 'main' }
                    steps {
                        script {
                            if (env.VERSION) {
                                sh './ci/jenkins-build.sh release "$VERSION"'
                            } else {
                                sh 'python3 ci/release.py keep'
                            }
                        }
                    }
                }
            }
            post {
                always {
                    junit testResults: 'target/jenkins/junit.xml,target/jenkins/gametests.xml', allowEmptyResults: false
                }
                success {
                    archiveArtifacts artifacts: 'target/jenkins/puffkin-X64-Linux*,target/jenkins/status.json', fingerprint: true
                }
            }
        }
        // Every build of main that gets here is a release.
        stage('Release') {
            when {
                branch 'main'
                expression { env.VERSION }
            }
            steps {
                withCredentials([usernamePassword(credentialsId: scm.userRemoteConfigs[0].credentialsId, usernameVariable: 'GITHUB_APP', passwordVariable: 'GITHUB_TOKEN')]) {
                    sh 'python3 ci/release.py publish'
                }
            }
        }
    }
}
